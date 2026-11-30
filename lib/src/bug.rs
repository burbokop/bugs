use std::cell::RefCell;
use std::rc::Rc;
use std::{cell::Ref, f64::consts::PI, time::Duration};

use chromosome::Chromosome;
use rand::Rng;
use rand::RngCore;
use serde::{Deserialize, Serialize};

use crate::chunk::Position;
use crate::color::Color;
use crate::genome::{self, body};
use crate::resources::{Resource, ResourceMap, RECIPES, RECIPE_COUNT};
use crate::species::{Member, Signature, SpeciesTags, Traits};
use crate::{
    brain::{self, Brain, VerboseOutput},
    environment::{Environment, EnvironmentRequest, Food, FoodCreateInfo},
    math::{noneg_float, sign, AbsAsNoNeg as _, Angle, Complex, DeltaAngle, NoNeg},
    time_point::TimePoint,
    utils::Float,
};

use crate::math::Point;

/// Tunable constants of bug physiology. Rates are per second.
pub mod physiology {
    use crate::{
        math::{noneg_float, NoNeg},
        utils::Float,
    };

    /// Eat (and drain) range per unit of size.
    pub const EAT_RANGE_PER_SIZE: NoNeg<Float> = noneg_float(20.);
    /// Protein in growth storage per unit of size.
    pub const GROWTH_PER_SIZE: NoNeg<Float> = noneg_float(10.);
    /// Resource capacity per unit of growth. Must stay a constant (see `Body::capacity`).
    pub const CAPACITY_PER_GROWTH: NoNeg<Float> = noneg_float(10.);
    /// A bug with less growth than this dies.
    pub const MIN_GROWTH: NoNeg<Float> = noneg_float(0.01);
    /// Growth burned per second when basal metabolism can't be paid with ATP at all
    /// (proportionally less when it is paid partially). Independent of size, so starving bugs
    /// die in bounded time instead of shrinking forever.
    pub const STARVATION_GROWTH_RATE: NoNeg<Float> = noneg_float(0.02);

    pub const BASAL_ATP_PER_SIZE: NoNeg<Float> = noneg_float(0.001);
    pub const MOTION_ATP_PER_DISTANCE_PER_SIZE: NoNeg<Float> = noneg_float(0.0005);
    pub const ROTATION_ATP_PER_RADIAN_PER_SIZE: NoNeg<Float> = noneg_float(0.0005);

    pub const EAT_RATE_PER_SIZE: NoNeg<Float> = noneg_float(0.3);
    pub const RECIPE_RATE_PER_SIZE: NoNeg<Float> = noneg_float(0.3);
    pub const GROWTH_RATE_PER_SIZE: NoNeg<Float> = noneg_float(0.5);
    pub const EMBRYO_CHARGE_RATE_PER_SIZE: NoNeg<Float> = noneg_float(0.3);
    pub const DRAIN_RATE_PER_SIZE: NoNeg<Float> = noneg_float(0.5);

    /// Fraction lost as heat when investing protein into growth.
    pub const GROWTH_LOSS: Float = 0.1;
    /// Fraction lost as heat when charging an embryo.
    pub const EMBRYO_CHARGE_LOSS: Float = 0.1;

    /// Embryo growth at which birth happens per unit of gene value and parent size.
    pub const EMBRYO_GROWTH_PER_GENE_PER_SIZE: NoNeg<Float> = noneg_float(5.);
    /// Newborn growth per unit of gene value.
    pub const NEWBORN_GROWTH_PER_GENE: NoNeg<Float> = noneg_float(2.5);
    pub const MIN_NEWBORN_GROWTH: NoNeg<Float> = noneg_float(0.05);
    pub const MAX_TWINS: usize = 8;

    /// Expelled resources are dropped as a pellet once there is at least this much of them.
    pub const PELLET_MIN: NoNeg<Float> = noneg_float(0.5);
}

use physiology::*;

/// Growth storage plus resource map. Both bugs and embryos have one.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Body {
    /// Protein invested into growth. Determines size and capacity.
    pub growth: NoNeg<Float>,
    pub resources: ResourceMap,
}

impl Default for Body {
    fn default() -> Self {
        Self {
            growth: noneg_float(0.),
            resources: Default::default(),
        }
    }
}

impl Body {
    pub fn size(&self) -> NoNeg<Float> {
        self.growth / GROWTH_PER_SIZE
    }

    /// Max total of the resource map. Linear in growth, so splitting a body into equal parts
    /// gives parts which are within their capacity.
    pub fn capacity(&self) -> NoNeg<Float> {
        capacity_of_growth(self.growth)
    }

    pub fn total(&self) -> NoNeg<Float> {
        self.growth + self.resources.total()
    }

    /// Everything the body consists of. Growth becomes protein.
    pub fn dissolve(self) -> ResourceMap {
        let mut result = self.resources;
        result.add(Resource::Protein, self.growth);
        result
    }

    /// One of `n` equal parts.
    fn part(&self, n: usize) -> Body {
        let factor = noneg_float(1. / n as Float);
        Body {
            growth: self.growth * factor,
            resources: self.resources.scaled(factor),
        }
    }

    /// Removes up to `amount` taken proportionally from growth and every resource.
    /// Returns what was removed (growth as protein).
    fn drain(&mut self, amount: NoNeg<Float>) -> ResourceMap {
        let total = self.total();
        if total == noneg_float(0.) {
            return Default::default();
        }
        let factor = if amount < total {
            amount / total
        } else {
            noneg_float(1.)
        };
        let mut drained = ResourceMap::default();
        for (r, a) in self.resources.iter().collect::<Vec<_>>() {
            drained.add(r, self.resources.take(r, a * factor));
        }
        let growth = self.growth * factor;
        self.growth = self.growth.limited_sub(growth);
        drained.add(Resource::Protein, growth);
        drained
    }
}

pub fn capacity_of_growth(growth: NoNeg<Float>) -> NoNeg<Float> {
    growth * CAPACITY_PER_GROWTH
}

/// A child being charged inside its parent.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Embryo {
    /// Mutated at conception.
    chromosome: Chromosome<Float>,
    body: Body,
    twins: usize,
    /// Growth each twin is born with.
    twin_growth: NoNeg<Float>,
}

impl Embryo {
    pub fn body(&self) -> &Body {
        &self.body
    }

    pub fn twins(&self) -> usize {
        self.twins
    }

    /// Embryo growth at which birth happens.
    pub fn growth_target(&self) -> NoNeg<Float> {
        self.twin_growth * noneg_float(self.twins as Float)
    }
}

pub struct BrainLog {
    pub input: brain::Input,
    pub output: brain::Output,
    pub activations: brain::Activations,
}

/// What the bio reactor and the body did during the last step. Amounts are per second.
#[derive(Debug, Clone, Default)]
pub struct ReactorLog {
    /// Units of reaction of each recipe.
    pub recipe_units: [Float; RECIPE_COUNT],
    /// Resources consumed from food.
    pub intake: ResourceMap,
    /// Resources expelled as waste or overflow.
    pub expelled: ResourceMap,
    /// Protein invested into growth.
    pub growth: Float,
    /// Resources moved into the embryo.
    pub embryo: Float,
    /// ATP spent on basal metabolism and motion.
    pub atp_spent: Float,
    /// Growth burned because of lack of ATP.
    pub starvation: Float,
    pub heat: Float,
}

/// Another bug drained by this one during the last step.
#[derive(Debug, Clone, Copy)]
pub struct DrainLink {
    pub target_id: usize,
    pub target_position: Point<Float>,
    /// Amount per second.
    pub rate: Float,
}

/// Traits expressed by genes (except the brain).
#[derive(Debug, Clone)]
struct Phenotype {
    max_age: Duration,
    max_growth: NoNeg<Float>,
    color: Color,
    vision_range: NoNeg<Float>,
    vision_half_arc: DeltaAngle<NoNeg<Float>>,
    embryo_growth_per_size: NoNeg<Float>,
    newborn_growth: NoNeg<Float>,
    embryo_growth_share: NoNeg<Float>,
    /// Normalized: sums to 1 (or all zeros).
    provision: [NoNeg<Float>; Resource::COUNT],
    consumption: [NoNeg<Float>; Resource::COUNT],
    waste_threshold: [NoNeg<Float>; Resource::COUNT],
    enzymes: [NoNeg<Float>; RECIPE_COUNT],
    drain_strength: NoNeg<Float>,
}

impl Phenotype {
    fn from_genes(genes: &[Float]) -> Self {
        assert_eq!(genes.len(), genome::LEN);
        let g = |i: usize| genes[i].abs_as_noneg();

        let max_age = Duration::from_secs_f64(
            genes[body::MAX_AGE].abs() * genes[body::SIZE].abs() * 60. * 60. * 24.,
        );
        static VISION_RANGE_MUL: NoNeg<Float> = noneg_float(100.);
        static VISION_ARC_MUL: NoNeg<Float> = noneg_float(0.1);
        let vision_half_arc = DeltaAngle::from_radians(
            noneg_float(0.5)
                / (g(body::VISION_RANGE).limited_sub(noneg_float(1.)) * VISION_ARC_MUL
                    + noneg_float(0.5 / PI)),
        );

        let provision_raw: [NoNeg<Float>; Resource::COUNT] =
            std::array::from_fn(|i| g(body::PROVISION.start + i));
        let provision_sum = provision_raw
            .iter()
            .fold(noneg_float(0.), |acc, x| acc + *x);
        let provision = if provision_sum == noneg_float(0.) {
            provision_raw
        } else {
            provision_raw.map(|x| x / provision_sum)
        };

        let newborn_growth = g(body::NEWBORN_SIZE) * NEWBORN_GROWTH_PER_GENE;

        Self {
            max_age,
            max_growth: g(body::SIZE) * GROWTH_PER_SIZE,
            color: Color {
                a: 1.,
                r: genes[body::COLOR.start].rem_euclid(1.),
                g: genes[body::COLOR.start + 1].rem_euclid(1.),
                b: genes[body::COLOR.start + 2].rem_euclid(1.),
            },
            vision_range: g(body::VISION_RANGE) * VISION_RANGE_MUL,
            vision_half_arc,
            embryo_growth_per_size: g(body::BABY_CHARGE_CAPACITY_PER_SIZE)
                * EMBRYO_GROWTH_PER_GENE_PER_SIZE,
            newborn_growth: if newborn_growth < MIN_NEWBORN_GROWTH {
                MIN_NEWBORN_GROWTH
            } else {
                newborn_growth
            },
            embryo_growth_share: NoNeg::wrap(genes[body::EMBRYO_GROWTH_SHARE].abs().min(1.))
                .unwrap(),
            provision,
            consumption: std::array::from_fn(|i| g(body::CONSUMPTION.start + i)),
            waste_threshold: std::array::from_fn(|i| g(body::WASTE_THRESHOLD.start + i)),
            enzymes: std::array::from_fn(|i| g(body::ENZYME.start + i)),
            drain_strength: g(body::DRAIN),
        }
    }

    /// Fraction of `food` this phenotype can consume.
    fn edibility(&self, food: &ResourceMap) -> NoNeg<Float> {
        let total = food.total();
        if total == noneg_float(0.) {
            return noneg_float(0.);
        }
        food.iter()
            .filter(|(r, _)| self.consumption[r.index()] > noneg_float(0.))
            .fold(noneg_float(0.), |acc, (_, a)| acc + a)
            / total
    }
}

struct GeneticFeatures {
    brain: Brain,
    signature: Signature,
    phenotype: Phenotype,
}

impl GeneticFeatures {
    fn from_chromosome(chromosome: &Chromosome<Float>) -> GeneticFeatures {
        let genes = &chromosome.genes;
        let phenotype = Phenotype::from_genes(genes);
        let brain = Brain::new(&genes[genome::BRAIN]);

        let signature = Signature::new(
            &brain,
            Traits {
                size: phenotype.max_growth.unwrap(),
                max_age_secs: phenotype.max_age.as_secs_f64(),
                baby_charge_capacity_per_size: phenotype.embryo_growth_per_size.unwrap(),
                vision_range: phenotype.vision_range.unwrap(),
                consumption: phenotype.consumption.map(|x| x.unwrap()),
                enzymes: phenotype.enzymes.map(|x| x.unwrap()),
                color: &phenotype.color,
            },
        );

        GeneticFeatures {
            brain,
            signature,
            phenotype,
        }
    }
}

#[derive(Serialize)]
pub struct Bug<T> {
    id: usize,
    species: SpeciesTags,
    chromosome: Chromosome<Float>,
    #[serde(skip)]
    signature: Signature,
    #[serde(skip)]
    crc: Float,
    #[serde(skip)]
    brain: Brain,
    #[serde(skip)]
    phenotype: Phenotype,
    #[serde(skip)]
    last_brain_log: Option<BrainLog>,
    #[serde(skip)]
    last_reactor_log: ReactorLog,
    position: Point<Float>,
    rotation: Angle<Float>,
    body: Body,
    embryo: Option<Embryo>,
    /// Resources waiting to be dropped as a pellet.
    expelled: ResourceMap,
    birth_instant: T,
    /// Consumed from food since the previous step.
    #[serde(skip)]
    intake: ResourceMap,
    /// Taken by drainers since the previous step.
    #[serde(skip)]
    drained: ResourceMap,
    #[serde(skip)]
    drain_link: Option<DrainLink>,
}

impl<T> Position for RefCell<Bug<T>> {
    fn position(&self) -> Point<Float> {
        self.borrow().position
    }
}

impl<'a, T> Position for Ref<'a, Bug<T>> {
    fn position(&self) -> Point<Float> {
        self.position
    }
}

impl<T> Position for Rc<RefCell<Bug<T>>> {
    fn position(&self) -> Point<Float> {
        self.borrow().position
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Bug<T> {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        #[derive(Deserialize)]
        struct TmpBug<T> {
            id: usize,
            species: SpeciesTags,
            chromosome: Chromosome<Float>,
            position: Point<Float>,
            rotation: Angle<Float>,
            body: Body,
            embryo: Option<Embryo>,
            expelled: ResourceMap,
            birth_instant: T,
        }

        let val = TmpBug::deserialize(deserializer)?;
        if val.chromosome.genes.len() != genome::LEN {
            return Err(serde::de::Error::custom(format!(
                "chromosome has {} genes, expected {} (save made by an older version?)",
                val.chromosome.genes.len(),
                genome::LEN
            )));
        }
        let mut bug = Self::new(
            val.id,
            val.species,
            val.chromosome,
            val.position,
            val.rotation,
            val.body,
            val.birth_instant,
        );
        bug.embryo = val.embryo;
        bug.expelled = val.expelled;
        Ok(bug)
    }
}

impl<T> Bug<T> {
    fn new(
        id: usize,
        species: SpeciesTags,
        chromosome: Chromosome<Float>,
        position: Point<Float>,
        rotation: Angle<Float>,
        body: Body,
        birth_instant: T,
    ) -> Self {
        let features = GeneticFeatures::from_chromosome(&chromosome);
        Self {
            id,
            species,
            crc: chromosome.genes.iter().sum(),
            chromosome,
            signature: features.signature,
            brain: features.brain,
            phenotype: features.phenotype,
            last_brain_log: None,
            last_reactor_log: Default::default(),
            position,
            rotation,
            body,
            embryo: None,
            expelled: Default::default(),
            birth_instant,
            intake: Default::default(),
            drained: Default::default(),
            drain_link: None,
        }
    }

    pub fn id(&self) -> usize {
        self.id
    }

    /// Species of this bug according to each speciation method.
    pub fn species(&self) -> SpeciesTags {
        self.species
    }

    pub fn signature(&self) -> &Signature {
        &self.signature
    }

    pub fn chromosome(&self) -> &Chromosome<Float> {
        &self.chromosome
    }

    pub(crate) fn chromosome_mut(&mut self) -> &mut Chromosome<Float> {
        &mut self.chromosome
    }

    pub fn brain(&self) -> &Brain {
        &self.brain
    }

    pub fn last_brain_log(&self) -> &Option<BrainLog> {
        &self.last_brain_log
    }

    pub fn last_reactor_log(&self) -> &ReactorLog {
        &self.last_reactor_log
    }

    pub fn drain_link(&self) -> Option<&DrainLink> {
        self.drain_link.as_ref()
    }

    pub fn rotation(&self) -> Angle<Float> {
        self.rotation
    }

    pub fn position(&self) -> Point<Float> {
        self.position
    }

    pub fn size(&self) -> NoNeg<Float> {
        self.body.size()
    }

    pub fn body(&self) -> &Body {
        &self.body
    }

    pub fn resources(&self) -> &ResourceMap {
        &self.body.resources
    }

    pub fn capacity(&self) -> NoNeg<Float> {
        self.body.capacity()
    }

    pub fn max_growth(&self) -> NoNeg<Float> {
        self.phenotype.max_growth
    }

    pub fn embryo(&self) -> Option<&Embryo> {
        self.embryo.as_ref()
    }

    /// Whether this bug is able to consume `resource` from food.
    pub fn consumes(&self, resource: Resource) -> bool {
        self.phenotype.consumption[resource.index()] > noneg_float(0.)
    }

    pub fn enzyme_level(&self, recipe: usize) -> NoNeg<Float> {
        self.phenotype.enzymes[recipe]
    }

    /// Fraction of capacity above which `resource` is expelled (>= 1 means never).
    pub fn waste_threshold(&self, resource: Resource) -> NoNeg<Float> {
        self.phenotype.waste_threshold[resource.index()]
    }

    pub fn drain_strength(&self) -> NoNeg<Float> {
        self.phenotype.drain_strength
    }

    pub fn age(&self, now: T) -> NoNeg<Float>
    where
        T: TimePoint,
    {
        NoNeg::wrap(
            now.duration_since(&self.birth_instant)
                .div_duration_f64(self.phenotype.max_age),
        )
        .unwrap()
    }

    pub fn color(&self) -> &Color {
        &self.phenotype.color
    }

    pub fn vision_range(&self) -> NoNeg<Float> {
        self.phenotype.vision_range
    }

    pub fn vision_half_arc(&self) -> DeltaAngle<NoNeg<Float>> {
        self.phenotype.vision_half_arc
    }

    pub fn eat_range(&self) -> NoNeg<Float> {
        self.size() * EAT_RANGE_PER_SIZE
    }

    /// Fraction of `food` this bug can consume.
    pub fn edibility(&self, food: &Food) -> NoNeg<Float> {
        self.phenotype.edibility(food.resources())
    }

    /// Whether this bug can see and eat `food`.
    pub(crate) fn can_eat(&self, food: &Food) -> bool {
        food.emitter() != Some(self.id) && self.edibility(food) > noneg_float(0.)
    }

    pub(crate) fn give_birth(
        next_id: &mut usize,
        species: SpeciesTags,
        chromosome: Chromosome<Float>,
        position: Point<Float>,
        rotation: Angle<Float>,
        body: Body,
        now: T,
    ) -> Self {
        *next_id += 1;
        Self::new(
            *next_id - 1,
            species,
            chromosome,
            position,
            rotation,
            body,
            now,
        )
    }

    /// A fully grown bug with a quarter of its capacity filled with sugar and a quarter with ATP.
    pub(crate) fn give_birth_to_founder(
        next_id: &mut usize,
        species: SpeciesTags,
        chromosome: Chromosome<Float>,
        position: Point<Float>,
        rotation: Angle<Float>,
        now: T,
    ) -> Self {
        let max_growth = Phenotype::from_genes(&chromosome.genes).max_growth;
        let quarter = capacity_of_growth(max_growth) * noneg_float(0.25);
        let body = Body {
            growth: max_growth,
            resources: [(Resource::Sugar, quarter), (Resource::Atp, quarter)]
                .into_iter()
                .collect(),
        };
        Self::give_birth(next_id, species, chromosome, position, rotation, body, now)
    }

    /// return in redians
    fn direction_to_bug(&self, other: &Self) -> Angle<Float> {
        (other.position() - self.position).angle()
    }

    /// return in redians
    fn direction_to_food(&self, other: &Food) -> Angle<Float> {
        (other.position() - self.position).angle()
    }

    pub fn find_nearest_bug_in_vision_arc<'a>(
        &self,
        env: &'a Environment<T>,
    ) -> Option<(Ref<'a, Self>, NoNeg<Float>)> {
        env.find_nearest_bug_in_vision_arc(
            self.position,
            self.phenotype.vision_range,
            self.rotation(),
            self.vision_half_arc(),
        )
    }

    /// Nearest food this bug can eat.
    pub fn find_nearest_food_in_vision_arc<'a>(
        &self,
        env: &'a Environment<T>,
    ) -> Option<(&'a Food, NoNeg<Float>)> {
        env.find_nearest_food_in_vision_arc(
            self.position,
            self.phenotype.vision_range,
            self.rotation(),
            self.vision_half_arc(),
            |food| self.can_eat(food),
        )
    }

    /// Consumes from `food` up to `max` of each resource, limited by capacity.
    /// Returns true if food is completely drained.
    pub(crate) fn eat(&mut self, food: &mut Food, max: &ResourceMap) -> bool {
        let capacity = self.capacity();
        for (r, amount) in max.iter() {
            let moved =
                food.resources_mut()
                    .transfer(&mut self.body.resources, r, amount, capacity);
            self.intake.add(r, moved);
        }
        food.resources().is_empty()
    }

    /// Makes this bug lose up to `amount` (from resources, growth and embryo proportionally).
    /// Lost resources are expelled. Returns how much was taken.
    pub(crate) fn get_drained(&mut self, amount: NoNeg<Float>) -> NoNeg<Float> {
        let embryo_total = self
            .embryo
            .as_ref()
            .map(|e| e.body.total())
            .unwrap_or(noneg_float(0.));
        let total = self.body.total() + embryo_total;
        if total == noneg_float(0.) {
            return noneg_float(0.);
        }
        let share = |part: NoNeg<Float>| amount * part / total;
        let mut drained = self.body.drain(share(self.body.total()));
        if let Some(embryo) = &mut self.embryo {
            drained.add_map(&embryo.body.drain(share(embryo_total)));
        }
        let taken = drained.total();
        self.drained.add_map(&drained);
        self.expelled.add_map(&drained);
        taken
    }

    pub(crate) fn set_drain_link(&mut self, link: DrainLink) {
        self.drain_link = Some(link);
    }

    /// Everything this bug consists of, for when it dies.
    pub(crate) fn remains(&self) -> ResourceMap {
        let mut result = self.body.dissolve();
        if let Some(embryo) = &self.embryo {
            result.add_map(&embryo.body.dissolve());
        }
        result.add_map(&self.expelled);
        result
    }

    pub fn crc(&self) -> Float {
        self.crc
    }

    /// Starts a new embryo if the target growth for it is meaningful.
    fn conceive<R: RngCore>(&mut self, rng: &mut R) {
        let target = self.phenotype.embryo_growth_per_size * self.size();
        if target < MIN_GROWTH {
            return;
        }
        let chromosome = self.chromosome.clone().mutated(|_, _| 0.01..0.8, 0.01, rng);
        let child = Phenotype::from_genes(&chromosome.genes);
        let twins = ((target / child.newborn_growth).unwrap().floor() as usize).clamp(1, MAX_TWINS);
        let per_twin = target / noneg_float(twins as Float);
        let twin_growth = if per_twin < child.max_growth {
            per_twin
        } else {
            child.max_growth
        };
        self.embryo = Some(Embryo {
            chromosome,
            body: Default::default(),
            twins,
            twin_growth,
        });
    }

    /// Moves up to `amount` of the embryo charge from the parent into the embryo.
    /// Returns how much left the parent and how much of that was lost as heat.
    fn charge_embryo(&mut self, amount: NoNeg<Float>) -> (NoNeg<Float>, NoNeg<Float>) {
        let Some(embryo) = &mut self.embryo else {
            return (noneg_float(0.), noneg_float(0.));
        };
        let keep = noneg_float(1. - EMBRYO_CHARGE_LOSS);
        let mut spent = noneg_float(0.);
        let mut heat = noneg_float(0.);

        {
            let wanted = amount * self.phenotype.embryo_growth_share;
            let room = embryo.growth_target().limited_sub(embryo.body.growth) / keep;
            let taken = self
                .body
                .resources
                .take(Resource::Protein, if wanted < room { wanted } else { room });
            embryo.body.growth += taken * keep;
            spent += taken;
            heat += taken.limited_sub(taken * keep);
        }

        let provisions = amount.limited_sub(amount * self.phenotype.embryo_growth_share);
        for r in Resource::ALL {
            let wanted = provisions * self.phenotype.provision[r.index()];
            let room = embryo
                .body
                .capacity()
                .limited_sub(embryo.body.resources.total())
                / keep;
            let taken = self
                .body
                .resources
                .take(r, if wanted < room { wanted } else { room });
            embryo.body.resources.add(r, taken * keep);
            spent += taken;
            heat += taken.limited_sub(taken * keep);
        }
        (spent, heat)
    }

    /// Pays up to `amount` of ATP. Returns the paid fraction (0..=1).
    fn spend_atp(&mut self, amount: NoNeg<Float>, log: &mut ReactorLog) -> Float {
        if amount == noneg_float(0.) {
            return 1.;
        }
        let paid = self.body.resources.take(Resource::Atp, amount);
        log.atp_spent += paid.unwrap();
        log.heat += paid.unwrap();
        (paid / amount).unwrap()
    }

    pub(crate) fn proceed<R: RngCore>(
        &mut self,
        env: &Environment<T>,
        dt: Duration,
        rng: &mut R,
    ) -> Vec<EnvironmentRequest>
    where
        T: TimePoint + Clone,
    {
        let mut requests: Vec<EnvironmentRequest> = Default::default();
        let t = NoNeg::wrap(dt.as_secs_f64()).unwrap();
        // Amounts in `log` are per step until converted into per second rates at the end
        let mut log = ReactorLog {
            intake: std::mem::take(&mut self.intake),
            ..Default::default()
        };
        let being_drained = !std::mem::take(&mut self.drained).is_empty();
        self.drain_link = None;

        let age = self.age(env.now().clone());
        if age > noneg_float(1.) {
            requests.push(EnvironmentRequest::Suicide);
            return requests;
        }

        struct NearestFoodInfo<'a> {
            food: &'a Food,
            brain_input: brain::FoodInfo,
        }

        struct NearestBugInfo {
            id: usize,
            position: Point<Float>,
            brain_input: brain::BugInfo,
        }

        let nearest_food = self
            .find_nearest_food_in_vision_arc(env)
            .map(|(food, dst)| NearestFoodInfo {
                food,
                brain_input: brain::FoodInfo {
                    dst,
                    direction: self.direction_to_food(food),
                    relative_radius: relative(food.radius(), self.eat_range()),
                    edibility: self.edibility(food),
                },
            });

        let nearest_bug =
            self.find_nearest_bug_in_vision_arc(env)
                .map(|(bug, dst)| NearestBugInfo {
                    id: bug.id,
                    position: bug.position,
                    brain_input: brain::BugInfo {
                        dst,
                        direction: self.direction_to_bug(&bug),
                        color: bug.color().clone(),
                        relative_radius: relative(bug.eat_range(), self.eat_range()),
                    },
                });

        let brain_input = brain::Input {
            resources: self.body.resources,
            capacity: self.capacity(),
            growth: self.body.growth,
            max_growth: self.phenotype.max_growth,
            embryo_growth: self
                .embryo
                .as_ref()
                .map(|e| e.body.growth)
                .unwrap_or(noneg_float(0.)),
            embryo_growth_target: self
                .embryo
                .as_ref()
                .map(|e| e.growth_target())
                .unwrap_or(noneg_float(0.)),
            being_drained,
            rotation: self.rotation,
            age,
            vision_range: self.phenotype.vision_range,
            nearest_food: nearest_food.as_ref().map(|x| x.brain_input.clone()),
            nearest_bug: nearest_bug.as_ref().map(|x| x.brain_input.clone()),
        };

        let VerboseOutput {
            output: brain_output,
            activations,
        } = self.brain.proceed_verbosely(brain_input.clone());

        let size = self.size();

        /* bio reactor */
        for (i, recipe) in RECIPES.iter().enumerate() {
            let units = brain_output.recipe_rates[i]
                * self.phenotype.enzymes[i]
                * RECIPE_RATE_PER_SIZE
                * size
                * t;
            let done = recipe.run(&mut self.body.resources, units);
            log.recipe_units[i] = done.unwrap();
            log.heat += (done * recipe.heat_per_unit()).unwrap();
        }

        /* basal metabolism. What can't be paid with ATP is burned from growth */
        {
            let needed = BASAL_ATP_PER_SIZE * size * t;
            let paid_fraction = self.spend_atp(needed, &mut log);
            let burn = STARVATION_GROWTH_RATE * t * NoNeg::wrap(1. - paid_fraction).unwrap();
            let burn = if burn < self.body.growth {
                burn
            } else {
                self.body.growth
            };
            self.body.growth = self.body.growth.limited_sub(burn);
            log.starvation += burn.unwrap();
            log.heat += burn.unwrap();
        }

        /* rotation */
        {
            let raw_delta = (self.rotation + brain_output.relative_desired_rotation)
                .signed_distance(self.rotation)
                .radians();

            if raw_delta.abs() > 0.001 {
                let wanted = sign(raw_delta)
                    * raw_delta
                        .abs()
                        .min(brain_output.rotation_velocity.unwrap().radians())
                    * 0.1
                    * dt.as_secs_f64();
                let paid = self.spend_atp(
                    wanted.abs_as_noneg() * ROTATION_ATP_PER_RADIAN_PER_SIZE * size,
                    &mut log,
                );
                self.rotation += DeltaAngle::from_radians(wanted * paid);
            }
        }

        /* motion */
        {
            let wanted = brain_output.velocity * dt.as_secs_f64();
            let paid = self.spend_atp(
                wanted.abs_as_noneg() * MOTION_ATP_PER_DISTANCE_PER_SIZE * size,
                &mut log,
            );
            let new_pos = Complex::from_cartesian(*self.position.x(), *self.position.y())
                + Complex::from_polar(wanted * paid, self.rotation);
            self.position = (*new_pos.real(), *new_pos.imag()).into();
        }

        /* growth investment */
        {
            let keep = noneg_float(1. - GROWTH_LOSS);
            let wanted = brain_output.growth_rate * GROWTH_RATE_PER_SIZE * size * t;
            let room = self.phenotype.max_growth.limited_sub(self.body.growth) / keep;
            let taken = self
                .body
                .resources
                .take(Resource::Protein, if wanted < room { wanted } else { room });
            self.body.growth += taken * keep;
            log.growth += taken.unwrap();
            log.heat += taken.limited_sub(taken * keep).unwrap();
        }

        /* embryo charging and birth */
        {
            let wanted = brain_output.baby_charging_rate * EMBRYO_CHARGE_RATE_PER_SIZE * size * t;
            if wanted > noneg_float(0.) && self.embryo.is_none() {
                self.conceive(rng);
            }
            let (spent, heat) = self.charge_embryo(wanted);
            log.embryo += spent.unwrap();
            log.heat += heat.unwrap();

            let ready = self.embryo.as_ref().is_some_and(|e| {
                e.body.growth.unwrap() >= e.growth_target().unwrap() * (1. - 1e-9)
            });
            if ready {
                let embryo = self.embryo.take().unwrap();
                requests.push(EnvironmentRequest::GiveBirth {
                    parent_species: self.species,
                    chromosome: embryo.chromosome,
                    position: self.position,
                    rotation: Angle::from_radians(rng.random_range(0. ..(PI * 2.))),
                    twins: embryo.twins,
                    body: embryo.body.part(embryo.twins),
                });
            }
        }

        /* eating */
        if let Some(nearest_food) = &nearest_food {
            if nearest_food.brain_input.dst < self.eat_range() + nearest_food.food.radius() {
                let max: ResourceMap = Resource::ALL
                    .into_iter()
                    .map(|r| {
                        (
                            r,
                            self.phenotype.consumption[r.index()] * EAT_RATE_PER_SIZE * size * t,
                        )
                    })
                    .collect();
                requests.push(EnvironmentRequest::TransferResourcesFromFoodToBug {
                    food_id: nearest_food.food.id(),
                    max,
                });
            }
        }

        /* draining */
        if let Some(nearest_bug) = &nearest_bug {
            let amount = brain_output.drain_rate
                * self.phenotype.drain_strength
                * DRAIN_RATE_PER_SIZE
                * size
                * t;
            if amount > noneg_float(0.) && nearest_bug.brain_input.dst < self.eat_range() {
                requests.push(EnvironmentRequest::Drain {
                    target_id: nearest_bug.id,
                    target_position: nearest_bug.position,
                    amount,
                });
            }
        }

        /* waste and overflow */
        {
            let capacity = self.capacity();
            for r in Resource::ALL {
                let threshold = capacity * self.phenotype.waste_threshold[r.index()];
                let excess = self.body.resources[r].limited_sub(threshold);
                let taken = self.body.resources.take(r, excess);
                self.expelled.add(r, taken);
                log.expelled.add(r, taken);
            }
            let overflow = self.body.resources.total().limited_sub(capacity);
            if overflow > noneg_float(0.) {
                let factor = overflow / self.body.resources.total();
                for (r, a) in self.body.resources.iter().collect::<Vec<_>>() {
                    let taken = self.body.resources.take(r, a * factor);
                    self.expelled.add(r, taken);
                    log.expelled.add(r, taken);
                }
            }
            if self.expelled.total() >= PELLET_MIN {
                requests.push(EnvironmentRequest::PlaceFood(FoodCreateInfo {
                    position: self.position,
                    resources: self.expelled.take_all(),
                    emitter: Some(self.id),
                }));
            }
        }

        /* per step amounts into per second rates */
        {
            let s = dt.as_secs_f64();
            let per_second = noneg_float(1. / s);
            log.recipe_units = log.recipe_units.map(|x| x / s);
            log.intake = log.intake.scaled(per_second);
            log.expelled = log.expelled.scaled(per_second);
            log.growth /= s;
            log.embryo /= s;
            log.atp_spent /= s;
            log.starvation /= s;
            log.heat /= s;
        }
        self.last_reactor_log = log;

        self.last_brain_log = Some(BrainLog {
            input: brain_input,
            output: brain_output,
            activations,
        });

        if self.body.growth < MIN_GROWTH {
            requests.push(EnvironmentRequest::Suicide);
        }
        requests
    }
}

/// `a / b`, or 0 if `b` is 0.
fn relative(a: NoNeg<Float>, b: NoNeg<Float>) -> NoNeg<Float> {
    if b == noneg_float(0.) {
        noneg_float(0.)
    } else {
        a / b
    }
}

impl<T> Member for Bug<T> {
    fn species(&self) -> SpeciesTags {
        self.species
    }

    fn set_species(&mut self, tags: SpeciesTags) {
        self.species = tags;
    }

    fn signature(&self) -> &Signature {
        &self.signature
    }

    fn color(&self) -> &Color {
        &self.phenotype.color
    }
}

#[cfg(test)]
pub(crate) fn signature_of_chromosome(chromosome: &Chromosome<Float>) -> Signature {
    GeneticFeatures::from_chromosome(chromosome).signature
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn body_drain_takes_proportionally() {
        let mut body = Body {
            growth: noneg_float(6.),
            resources: ResourceMap::single(Resource::Sugar, noneg_float(4.)),
        };
        let drained = body.drain(noneg_float(5.));
        assert!((drained.total().unwrap() - 5.).abs() < 1e-9);
        assert!((drained[Resource::Protein].unwrap() - 3.).abs() < 1e-9);
        assert!((body.growth.unwrap() - 3.).abs() < 1e-9);
        assert!((body.resources[Resource::Sugar].unwrap() - 2.).abs() < 1e-9);
    }

    #[test]
    fn body_part_stays_within_capacity() {
        let body = Body {
            growth: noneg_float(3.),
            resources: ResourceMap::single(Resource::Atp, capacity_of_growth(noneg_float(3.))),
        };
        let part = body.part(3);
        assert!(part.resources.total().unwrap() <= part.capacity().unwrap() + 1e-9);
    }

    #[test]
    fn dissolve_turns_growth_into_protein() {
        let body = Body {
            growth: noneg_float(2.),
            resources: ResourceMap::single(Resource::Protein, noneg_float(1.)),
        };
        assert_eq!(body.dissolve()[Resource::Protein], noneg_float(3.));
    }
}
