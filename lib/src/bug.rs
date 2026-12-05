use crate::utils::float_consts::PI;
use std::cell::RefCell;
use std::rc::Rc;
use std::{cell::Ref, time::Duration};

use chromosome::Chromosome;
use rand::Rng;
use rand::RngCore;
use serde::{Deserialize, Serialize};

use crate::chunk::Position;
use crate::color::Color;
use crate::genome::{self, body};
use crate::physics;
use crate::resources::{Resource, ResourceMap, RECIPES, RECIPE_COUNT, RECIPE_HEAT_PER_UNIT};
use crate::shape::{
    point_separation, separation, BodyGeometry, BodyShape, Decoration, RoundedPolygon, V2,
};
use crate::species::{Member, Signature, SpeciesTags, Traits};
use crate::{
    brain::{self, Brain, VerboseOutput},
    environment::{food_radius, Environment, EnvironmentRequest, Food, FoodCreateInfo, Rules},
    math::{noneg_float, sign, AbsAsNoNeg as _, Angle, DeltaAngle, NoNeg},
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

    /// Protein in growth storage per unit of size.
    pub const GROWTH_PER_SIZE: NoNeg<Float> = noneg_float(10.);
    /// Resource capacity per unit of growth. Must stay a constant (see `Body::capacity`).
    pub const CAPACITY_PER_GROWTH: NoNeg<Float> = noneg_float(10.);
    /// A bug with less growth than this dies.
    pub const MIN_GROWTH: NoNeg<Float> = noneg_float(0.01);
    /// A bug dies when its growth falls below this fraction of the largest growth it ever had
    /// (starving or drained bugs don't shrink indefinitely).
    pub const MIN_GROWTH_OF_PEAK: NoNeg<Float> = noneg_float(0.5);
    /// Growth burned per second when basal metabolism can't be paid with ATP at all
    /// (proportionally less when it is paid partially). Independent of size, so starving bugs
    /// die in bounded time instead of shrinking forever.
    pub const STARVATION_GROWTH_RATE: NoNeg<Float> = noneg_float(0.02);

    pub const BASAL_ATP_PER_SIZE: NoNeg<Float> = noneg_float(0.001);
    /// Upkeep of metabolic machinery, paid with basal metabolism whether it is used or not:
    /// ATP per second per unit of gene value per unit of size. Creates pressure to drop unused
    /// pathways and keeps gene values from growing without bound.
    pub const ENZYME_UPKEEP: NoNeg<Float> = noneg_float(0.0002);
    pub const CONSUMPTION_UPKEEP: NoNeg<Float> = noneg_float(0.0001);
    pub const DRAIN_UPKEEP: NoNeg<Float> = noneg_float(0.0002);
    /// Wanted angular velocity per radian of the remaining turn (capped by the rotation velocity
    /// output). With a slower turn, bugs moving forward circle around food beside them.
    pub const ROTATION_GAIN: Float = 2.;
    /// ATP per unit of work done by the thrust (|force × distance|). A founder (size 1) cruising
    /// at 5 per second pays ~0.0006 ATP per unit of distance. Faster motion and more drag
    /// (wider, blunter bodies) cost more per distance.
    pub const MOTION_ATP_PER_WORK: Float = 1e-6;
    /// The largest thrust per unit of the body's cross-section across the heading (frontal width
    /// × depth), like the strength of a muscle grows with its cross-section. A founder's top
    /// speed is ~7 per second. Bigger bugs are faster (thrust grows with length², drag with
    /// length), slender and pointed bodies are faster, wide and blunt ones slower.
    pub const MAX_THRUST_PER_CROSS_SECTION: Float = 840. / 144.;
    /// A bug applies the thrust which reaches the wanted velocity within about this time (if its
    /// muscles can).
    pub const MOTION_RESPONSE_TIME: Float = 0.3;
    /// ATP per unit of work done by the turning torque (|torque × angle|). A founder (size 1)
    /// turning steadily at 1 rad/s pays ~0.0006 ATP per radian. Bigger, heavier, longer and
    /// more elongated bugs pay more.
    pub const ROTATION_ATP_PER_WORK: Float = 1.15e-7;
    /// A bug applies the torque which reaches the wanted angular velocity within about this time,
    /// regardless of its inertia (so heavier bugs need more torque to turn as fast).
    pub const ROTATION_RESPONSE_TIME: Float = 0.2;

    /// Eating rate (per unit of consumption gene) of one touching food item, per unit of the
    /// contact's length (the item's diameter, at most the bug's length). A founder touching a
    /// typical item (diameter 4) eats 0.3 per second, as before.
    pub const EAT_RATE_PER_CONTACT_LENGTH: Float = 0.075;
    /// The most a bug can eat (per unit of consumption gene and metabolic size) per second,
    /// whatever touches it: three typical items for a founder. A wide body touching many items
    /// in dense food eats faster than a slender one.
    pub const EAT_CAPACITY_PER_SIZE: NoNeg<Float> = noneg_float(0.9);
    /// In worlds following Kleiber's law (see [`crate::environment::Rules`]) metabolic rates (bio
    /// reactor, eating capacity, growth and embryo investment, drain, basal metabolism and
    /// upkeep) grow with `size^KLEIBER_EXPONENT`: per unit of tissue small bugs live faster.
    /// Founders (size 1) are unaffected.
    pub const KLEIBER_EXPONENT: Float = 0.75;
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
    pub const NEWBORN_GROWTH_PER_GENE: NoNeg<Float> = noneg_float(1.25);
    pub const MIN_NEWBORN_GROWTH: NoNeg<Float> = noneg_float(0.05);
    pub const MAX_TWINS: usize = 8;
    /// An embryo with less than this left after reabsorbing is aborted.
    pub const EMPTY_EMBRYO: NoNeg<Float> = noneg_float(1e-6);

    /// Expelled resources are dropped as a pellet once there is at least this much of them per
    /// unit of size. Waste production scales with size too, so bugs of any size drop pellets at
    /// a similar rate.
    pub const PELLET_PER_SIZE: NoNeg<Float> = noneg_float(1.);
    /// Smallest pellet, so tiny bugs don't drop crumbs every step.
    pub const MIN_PELLET: NoNeg<Float> = noneg_float(0.1);

    /// Body volume per unit of growth: protein pays for volume (see
    /// [`crate::shape::BodyGeometry`]), whatever the shape and proportions, so lengths grow with
    /// the cube root of growth. Calibrated so a founder (a capsule half as wide as long, growth
    /// 10) is 24 long.
    pub static VOLUME_PER_GROWTH: std::sync::LazyLock<Float> = std::sync::LazyLock::new(|| {
        crate::shape::BodyGeometry::new(crate::shape::BodyShape::Capsule, 0.5).volume * 1728. / 10.
    });
    /// Body proportions (half width / half length) are `2^gene`, with the gene clamped to
    /// `-MAX_ASPECT_GENE..MAX_ASPECT_GENE` (from 8 times longer than wide to 8 times wider).
    pub const MAX_ASPECT_GENE: Float = 3.;
    /// The collision shape is the hit box shrunk by this fraction of the shorter half axis, so a
    /// bug resting against food or another bug still touches it with its hit box.
    pub const COLLISION_MARGIN_PER_HALF_AXIS: Float = 0.2;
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
    /// Resources taken back from the embryo (growth as protein).
    pub embryo_reabsorbed: Float,
    /// ATP spent on basal metabolism (including machinery upkeep) and motion.
    pub atp_spent: Float,
    /// Part of basal metabolism needed for machinery upkeep (enzymes, consumption, drain).
    pub upkeep: Float,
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
    /// ATP per second per unit of size needed to maintain enzymes, consumption and drain.
    upkeep_per_size: NoNeg<Float>,
    /// Bit `r.index()` is set for every resource `r` this phenotype can consume.
    diet_mask: u8,
    body_shape: BodyShape,
    decoration: Decoration,
    /// Half width / half length.
    aspect: Float,
    /// Of the body shape with these proportions, for half length 1.
    geometry: BodyGeometry,
}

impl Phenotype {
    fn from_genes(genes: &[Float]) -> Self {
        assert_eq!(genes.len(), genome::LEN);
        // Genes of abilities (enzymes, consumption, drain) are read as `max(0, x)`: a negative
        // value switches the ability off. For other genes the sign has no meaning, they are read
        // as `abs(x)`. Mutation treats all genes the same.
        let g = |i: usize| genes[i].abs_as_noneg();
        let ability = |i: usize| NoNeg::wrap(genes[i].max(0.)).unwrap();

        let max_age = Duration::from_secs_f64(
            (genes[body::MAX_AGE].abs() * genes[body::SIZE].abs() * 60. * 60. * 24.) as f64,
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
        let body_shape = BodyShape::ALL[argmax(&genes[body::SHAPE])];
        let aspect =
            (2. as Float).powf(genes[body::ASPECT].clamp(-MAX_ASPECT_GENE, MAX_ASPECT_GENE));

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
            consumption: std::array::from_fn(|i| ability(body::CONSUMPTION.start + i)),
            waste_threshold: std::array::from_fn(|i| g(body::WASTE_THRESHOLD.start + i)),
            enzymes: std::array::from_fn(|i| ability(body::ENZYME.start + i)),
            drain_strength: ability(body::DRAIN),
            // disabled abilities cost nothing
            body_shape,
            decoration: Decoration::ALL[argmax(&genes[body::DECORATION])],
            aspect,
            geometry: BodyGeometry::new(body_shape, aspect),
            diet_mask: (0..Resource::COUNT).fold(0, |mask, i| {
                mask | (((ability(body::CONSUMPTION.start + i) > noneg_float(0.)) as u8) << i)
            }),
            upkeep_per_size: {
                let sum = |range: std::ops::Range<usize>| {
                    range.fold(noneg_float(0.), |acc, i| acc + ability(i))
                };
                sum(body::ENZYME) * ENZYME_UPKEEP
                    + sum(body::CONSUMPTION) * CONSUMPTION_UPKEEP
                    + ability(body::DRAIN) * DRAIN_UPKEEP
            },
        }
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
                max_age_secs: phenotype.max_age.as_secs_f64() as Float,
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
    /// Boxed, like the brain log: they are big (~7 KB together) and rarely used compared to
    /// the rest, so the bug stays small and the passes over all bugs (physics, searches) touch
    /// fewer cache lines.
    #[serde(skip)]
    brain: Box<Brain>,
    #[serde(skip)]
    phenotype: Phenotype,
    /// Input of the last brain step. The rest of the brain log (output and activations) is
    /// computed from it on demand (see [`Bug::last_brain_log`]): only the selected bug's is
    /// ever shown, so storing it for every bug every step would be wasted work.
    #[serde(skip)]
    last_brain_input: Option<Box<brain::Input>>,
    #[serde(skip)]
    last_reactor_log: ReactorLog,
    position: Point<Float>,
    rotation: Angle<Float>,
    velocity: V2,
    /// Radians per second.
    angular_velocity: Float,
    /// Unit vector of `rotation` (cached).
    #[serde(skip)]
    heading: V2,
    /// Cached, see [`Self::half_length`].
    #[serde(skip)]
    half_length: Float,
    /// Cached, see [`Self::local_hit_shape`].
    #[serde(skip)]
    local_hit_shape: RoundedPolygon,
    /// Cached, see [`Self::bounding_radius`].
    #[serde(skip)]
    bounding_radius: Float,
    /// Growth the cached dimensions were computed for.
    #[serde(skip)]
    dimensions_of_growth: Float,
    /// Max amount of each resource to eat during the current step (eating capacity).
    #[serde(skip)]
    eat_budget: ResourceMap,
    /// Length of the current step.
    #[serde(skip)]
    step_seconds: Float,
    /// Amount to drain from a touching bug during the current step.
    #[serde(skip)]
    drain_budget: NoNeg<Float>,
    /// Terminal speed along the heading the thrust of the current step leads to.
    #[serde(skip)]
    target_speed: Float,
    /// Angular velocity the torque of the current step leads to.
    #[serde(skip)]
    target_angular_velocity: Float,
    body: Body,
    /// Largest growth this bug ever had.
    peak_growth: NoNeg<Float>,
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
            #[serde(default)]
            velocity: V2,
            #[serde(default)]
            angular_velocity: Float,
            body: Body,
            /// Missing in saves made before it was introduced: the current growth is used.
            #[serde(default)]
            peak_growth: Option<NoNeg<Float>>,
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
        bug.velocity = val.velocity;
        bug.angular_velocity = val.angular_velocity;
        if let Some(peak) = val.peak_growth {
            bug.peak_growth = peak;
        }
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
        let mut bug = Self {
            id,
            species,
            crc: chromosome.genes.iter().sum(),
            chromosome,
            signature: features.signature,
            brain: Box::new(features.brain),
            phenotype: features.phenotype,
            last_brain_input: None,
            last_reactor_log: Default::default(),
            position,
            rotation,
            velocity: V2::ZERO,
            angular_velocity: 0.,
            heading: V2::new(rotation.cos(), rotation.sin()),
            half_length: 0.,
            local_hit_shape: RoundedPolygon::circle(V2::ZERO, 0.),
            bounding_radius: 0.,
            dimensions_of_growth: Float::NAN,
            eat_budget: Default::default(),
            step_seconds: 0.,
            drain_budget: noneg_float(0.),
            target_speed: 0.,
            target_angular_velocity: 0.,
            body,
            embryo: None,
            expelled: Default::default(),
            birth_instant,
            intake: Default::default(),
            drained: Default::default(),
            drain_link: None,
            peak_growth: body.growth,
        };
        bug.refresh_dimensions();
        bug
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

    /// Strongly mutates every gene of this bug and of its embryo (if any). Takes effect
    /// immediately: traits, brain and signature are recomputed. The body (growth, resources)
    /// and species tags stay as they are.
    pub(crate) fn irradiate<R: RngCore>(&mut self, rng: &mut R) {
        self.chromosome.mutate(|_, _| 0.001..1., 1., rng);
        if let Some(embryo) = &mut self.embryo {
            embryo.chromosome.mutate(|_, _| 0.001..1., 1., rng);
        }
        let features = GeneticFeatures::from_chromosome(&self.chromosome);
        self.crc = self.chromosome.genes.iter().sum();
        self.signature = features.signature;
        self.brain = Box::new(features.brain);
        self.phenotype = features.phenotype;
        self.dimensions_of_growth = Float::NAN;
        self.refresh_dimensions();
    }

    pub fn brain(&self) -> &Brain {
        &self.brain
    }

    /// Brain log of the last step, recomputed from its input (a forward pass of the brain).
    pub fn last_brain_log(&self) -> Option<BrainLog> {
        self.last_brain_input.as_deref().map(|input| {
            let VerboseOutput {
                output,
                activations,
            } = self.brain.proceed_verbosely(input);
            BrainLog {
                input: input.clone(),
                output,
                activations,
            }
        })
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

    pub fn velocity(&self) -> V2 {
        self.velocity
    }

    /// Radians per second.
    pub fn angular_velocity(&self) -> Float {
        self.angular_velocity
    }

    /// Everything the bug consists of: body, embryo and expelled resources not dropped yet.
    pub fn mass(&self) -> Float {
        let embryo = self
            .embryo
            .as_ref()
            .map(|e| e.body.total())
            .unwrap_or(noneg_float(0.));
        (self.body.total() + embryo + self.expelled.total())
            .unwrap()
            .max(physics::MIN_MASS)
    }

    pub fn body_shape(&self) -> BodyShape {
        self.phenotype.body_shape
    }

    pub fn decoration(&self) -> Decoration {
        self.phenotype.decoration
    }

    /// Half width / half length (from 1/8 to 8).
    pub fn aspect(&self) -> Float {
        self.phenotype.aspect
    }

    /// Half of the body length: the distance from the position to the front (and the back).
    /// The body volume is proportional to growth.
    pub fn half_length(&self) -> Float {
        self.half_length
    }

    /// Recomputes the cached [`Self::half_length`]. Must be called whenever growth or the
    /// phenotype changes.
    fn refresh_dimensions(&mut self) {
        let growth = self.body.growth.unwrap();
        if growth == self.dimensions_of_growth {
            return;
        }
        self.dimensions_of_growth = growth;
        self.half_length = (growth * *VOLUME_PER_GROWTH / self.phenotype.geometry.volume).cbrt();
        self.local_hit_shape = self
            .phenotype
            .body_shape
            .polygon(self.half_length, self.half_width());
        self.bounding_radius = self.local_hit_shape.bounding_radius();
    }

    /// Area of the body's cross-section across the heading (frontal width × depth).
    pub fn cross_section(&self) -> Float {
        let l = self.half_length;
        2. * self.half_width() * self.phenotype.geometry.depth * l
    }

    pub fn half_width(&self) -> Float {
        self.half_length() * self.phenotype.aspect
    }

    /// Area of the body's outline.
    pub fn area(&self) -> Float {
        self.phenotype.geometry.area * self.half_length * self.half_length
    }

    /// How far the body reaches from the position along its longer axis.
    pub fn reach(&self) -> Float {
        self.half_length() * self.phenotype.aspect.max(1.)
    }

    /// The body relative to the bug's position, facing +x.
    pub fn local_hit_shape(&self) -> RoundedPolygon {
        self.local_hit_shape
    }

    /// The body in world coordinates. It is both the visual border and the hit box for eating
    /// and draining.
    pub fn hit_shape(&self) -> RoundedPolygon {
        self.local_hit_shape()
            .transformed(self.position.into(), self.heading.x, self.heading.y)
    }

    /// The collision shape in world coordinates: the hit box shrunk by
    /// [`Self::collision_margin`].
    pub fn collision_shape(&self) -> RoundedPolygon {
        let hit = self.hit_shape();
        hit.with_radius(hit.radius - self.collision_margin())
    }

    /// How much smaller (in rounding radius) the collision shape is than [`Self::hit_shape`].
    pub(crate) fn collision_margin(&self) -> Float {
        COLLISION_MARGIN_PER_HALF_AXIS * self.half_length() * self.phenotype.aspect.min(1.)
    }

    /// Unit vector of the heading.
    pub fn heading(&self) -> V2 {
        self.heading
    }

    /// Moment of inertia: mass times the squared radius of gyration of the body.
    pub fn moment_of_inertia(&self) -> Float {
        let l = self.half_length();
        self.mass() * self.phenotype.geometry.gyration_radius_sqr * l * l
    }

    /// Pays `cost` ATP for motion during a step of `dt` seconds. Returns the paid fraction.
    fn pay_for_motion(&mut self, cost: Float, dt: Float) -> Float {
        if cost <= 0. {
            return 1.;
        }
        let paid = self
            .body
            .resources
            .take(Resource::Atp, NoNeg::wrap(cost).unwrap())
            .unwrap();
        // logs of the step are per second already; motion turns all its ATP into heat
        self.last_reactor_log.atp_spent += paid / dt;
        self.last_reactor_log.heat += paid / dt;
        paid / cost
    }

    /// Moves the bug for `dt` seconds. Its muscles drive it towards the wanted speed along the
    /// heading and the wanted angular velocity (see [`physics::drive`]) against drag, which
    /// depends on the body geometry: forward drag on the front, sideways drag on the sides.
    /// The thrust is limited by the size. The work of thrust and torque is paid with ATP (less
    /// ATP, less force).
    /// Returns the mass the step was computed with.
    pub(crate) fn integrate(&mut self, dt: Float) -> Float {
        let mass = self.mass();
        let l = self.half_length();
        let g = self.phenotype.geometry;
        let (forward_drag, side_drag) = (
            physics::BODY_DRAG * g.forward_drag * l,
            physics::BODY_DRAG * g.side_drag * l,
        );
        if forward_drag <= 0. || side_drag <= 0. {
            return mass;
        }

        /* along the heading and sideways */
        let (heading, side) = (self.heading, V2::new(-self.heading.y, self.heading.x));
        let (forward_v, side_v) = (self.velocity.dot(heading), self.velocity.dot(side));
        let forward = physics::Relaxation::new(forward_drag / mass, dt);
        let wanted_thrust = physics::drive(
            forward_v,
            self.target_speed,
            forward_drag,
            mass,
            MOTION_RESPONSE_TIME,
            MAX_THRUST_PER_CROSS_SECTION * self.cross_section(),
            &forward,
        );
        let thrust = if wanted_thrust != 0. {
            let (_, distance) = forward.apply_scalar(forward_v, wanted_thrust / forward_drag);
            wanted_thrust
                * self.pay_for_motion(MOTION_ATP_PER_WORK * (wanted_thrust * distance).abs(), dt)
        } else {
            0.
        };
        let (forward_v, forward_d) = forward.apply_scalar(forward_v, thrust / forward_drag);
        let (side_v, side_d) =
            physics::Relaxation::new(side_drag / mass, dt).apply_scalar(side_v, 0.);
        self.velocity = heading * forward_v + side * side_v;
        self.position = (V2::from(self.position) + heading * forward_d + side * side_d).into();

        /* rotation */
        let inertia = mass * g.gyration_radius_sqr * l * l;
        let drag = physics::BODY_DRAG * g.rotation_drag * l * l * l;
        if drag <= 0. {
            return mass;
        }
        let rotation = physics::Relaxation::new(drag / inertia, dt);
        let w0 = self.angular_velocity;
        let wanted_torque = physics::drive(
            w0,
            self.target_angular_velocity,
            drag,
            inertia,
            ROTATION_RESPONSE_TIME,
            Float::INFINITY,
            &rotation,
        );
        let torque = if wanted_torque != 0. {
            let (_, turn) = rotation.apply_scalar(w0, wanted_torque / drag);
            wanted_torque
                * self.pay_for_motion(ROTATION_ATP_PER_WORK * (wanted_torque * turn).abs(), dt)
        } else {
            0.
        };
        let (angular_velocity, turn) = rotation.apply_scalar(w0, torque / drag);
        self.angular_velocity = angular_velocity;
        if turn != 0. {
            self.rotation += DeltaAngle::from_radians(turn);
            self.heading = V2::new(self.rotation.cos(), self.rotation.sin());
        }
        mass
    }

    /// Changes the velocity by `dv`.
    pub(crate) fn push(&mut self, dv: V2) {
        self.velocity += dv;
    }

    /// Moves the bug by `offset` without changing its velocity.
    pub(crate) fn shift(&mut self, offset: V2) {
        self.position = (V2::from(self.position) + offset).into();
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

    /// Largest growth this bug ever had.
    pub fn peak_growth(&self) -> NoNeg<Float> {
        self.peak_growth
    }

    /// The bug dies when its growth falls below this: half of its peak growth, and at least
    /// [`physiology::MIN_GROWTH`].
    pub fn min_growth(&self) -> NoNeg<Float> {
        let of_peak = self.peak_growth * MIN_GROWTH_OF_PEAK;
        if of_peak > MIN_GROWTH {
            of_peak
        } else {
            MIN_GROWTH
        }
    }

    pub fn embryo(&self) -> Option<&Embryo> {
        self.embryo.as_ref()
    }

    /// Expelled resources (waste, overflow, drained) not yet dropped as pellets.
    /// Once their total reaches [`Self::pellet_size`], each resource is dropped as its own pellet.
    pub fn pending_expelled(&self) -> &ResourceMap {
        &self.expelled
    }

    /// Amount of expelled resources at which they are dropped as a pellet. Scales with size.
    pub fn pellet_size(&self) -> NoNeg<Float> {
        let size = PELLET_PER_SIZE * self.size();
        if size < MIN_PELLET {
            MIN_PELLET
        } else {
            size
        }
    }

    /// Whether this bug is able to consume `resource` from food.
    pub fn consumes(&self, resource: Resource) -> bool {
        self.phenotype.consumption[resource.index()] > noneg_float(0.)
    }

    /// Consumption gene value of `resource` (0 means it can't be consumed).
    pub fn consumption_rate(&self, resource: Resource) -> NoNeg<Float> {
        self.phenotype.consumption[resource.index()]
    }

    /// ATP per second this bug pays to maintain its metabolic machinery.
    pub fn upkeep(&self, rules: &Rules) -> NoNeg<Float> {
        self.phenotype.upkeep_per_size * self.metabolic_size(rules)
    }

    /// Size which metabolic rates scale with: `size^KLEIBER_EXPONENT` if the world follows
    /// Kleiber's law, the size otherwise.
    pub fn metabolic_size(&self, rules: &Rules) -> NoNeg<Float> {
        if rules.kleiber {
            NoNeg::wrap(self.size().unwrap().powf(KLEIBER_EXPONENT)).unwrap()
        } else {
            self.size()
        }
    }

    pub fn enzyme_level(&self, recipe: usize) -> NoNeg<Float> {
        self.phenotype.enzymes[recipe]
    }

    /// Fraction of capacity above which `resource` is expelled (>= 1 means never).
    pub fn waste_threshold(&self, resource: Resource) -> NoNeg<Float> {
        self.phenotype.waste_threshold[resource.index()]
    }

    /// Amount of `resource` above which it is currently expelled (genes scaled by the last expel
    /// output of the net). `None` if genes never expel it.
    pub fn expel_threshold(&self, resource: Resource) -> Option<NoNeg<Float>> {
        let gene = self.phenotype.waste_threshold[resource.index()];
        if gene >= noneg_float(1.) {
            return None;
        }
        let expel = self
            .last_brain_input
            .as_deref()
            .map(|input| self.brain.proceed(input).expel_rate)
            .unwrap_or(noneg_float(0.));
        Some(self.capacity() * effective_waste_threshold(gene, expel))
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
                .div_duration_f64(self.phenotype.max_age) as Float,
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

    /// Radius around the position containing the whole body.
    pub fn bounding_radius(&self) -> Float {
        self.bounding_radius
    }

    /// Whether this bug can see and eat `food`.
    /// Hot: called for every food item in vision range of every bug on every step.
    pub(crate) fn can_eat(&self, food: &Food) -> bool {
        (1 << food.resource().index()) & self.phenotype.diet_mask != 0
            && food.emitter() != Some(self.id)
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
            self.phenotype.diet_mask,
            |food| self.can_eat(food),
        )
    }

    /// Eats from touching `food` during the current step: as much as the contact allows (see
    /// [`physiology::EAT_RATE_PER_CONTACT_LENGTH`]), limited by what is left of the eating
    /// capacity of the step and by the room in the body. Returns true if food is completely
    /// eaten.
    pub(crate) fn eat(&mut self, food: &mut Food) -> bool {
        let r = food.resource();
        let room = self.capacity().limited_sub(self.body.resources.total());
        let contact = (2. * food.radius().unwrap()).min(2. * self.reach());
        let by_contact = NoNeg::wrap(
            self.phenotype.consumption[r.index()].unwrap()
                * EAT_RATE_PER_CONTACT_LENGTH
                * contact
                * self.step_seconds,
        )
        .unwrap();
        let mut wanted = self.eat_budget[r];
        for limit in [room, by_contact] {
            if limit < wanted {
                wanted = limit;
            }
        }
        let moved = food.take(wanted);
        self.eat_budget.take(r, moved);
        self.body.resources.add(r, moved);
        self.intake.add(r, moved);
        food.is_empty()
    }

    /// Whether this bug wants to eat anything more during the current step.
    pub(crate) fn is_hungry_for(&self, food: &Food) -> bool {
        self.eat_budget[food.resource()] > noneg_float(0.) && self.can_eat(food)
    }

    /// How much this bug drains during the current step from a bug it touches.
    pub(crate) fn drain_budget(&self) -> NoNeg<Float> {
        self.drain_budget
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
        self.refresh_dimensions();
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

    /// Takes up to `amount` back from the embryo (proportionally from its growth and provisions,
    /// growth becomes protein), limited by the parent capacity: what doesn't fit stays in the
    /// embryo. An emptied embryo is aborted. Returns how much the parent gained and the heat lost.
    fn reabsorb_embryo(&mut self, amount: NoNeg<Float>) -> (NoNeg<Float>, NoNeg<Float>) {
        let Some(embryo) = &mut self.embryo else {
            return (noneg_float(0.), noneg_float(0.));
        };
        let keep = noneg_float(1. - EMBRYO_CHARGE_LOSS);
        let room = self
            .body
            .capacity()
            .limited_sub(self.body.resources.total())
            / keep;
        let taken = embryo.body.drain(if amount < room { amount } else { room });
        let gained = taken.scaled(keep);
        self.body.resources.add_map(&gained);
        let heat = taken.total().limited_sub(gained.total());
        if embryo.body.total() <= EMPTY_EMBRYO {
            // leftover dust is lost as heat
            let dust = embryo.body.total();
            self.embryo = None;
            return (gained.total(), heat + dust);
        }
        (gained.total(), heat)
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
        requests: &mut Vec<EnvironmentRequest>,
    ) where
        T: TimePoint + Clone,
    {
        let t = NoNeg::wrap(dt.as_secs_f64() as Float).unwrap();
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
            return;
        }

        // what the bug sees only feeds its brain: eating and draining work by touch
        let reach = noneg_float(self.reach());
        // distances are gaps between collision surfaces (0 when touching)
        let own = self.collision_shape();
        let surface_gap = |distance: Float| NoNeg::wrap(distance.max(0.)).unwrap();
        let nearest_food =
            self.find_nearest_food_in_vision_arc(env)
                .map(|(food, _)| brain::FoodInfo {
                    gap: surface_gap(
                        point_separation(&own, food.position().into(), self.heading)
                            .distance(own.radius, food.radius().unwrap()),
                    ),
                    direction: self.direction_to_food(food),
                    relative_radius: relative(food.radius(), reach),
                    appetite: self.phenotype.consumption[food.resource().index()],
                });

        let nearest_bug = self
            .find_nearest_bug_in_vision_arc(env)
            .map(|(bug, _)| brain::BugInfo {
                gap: {
                    let other = bug.collision_shape();
                    surface_gap(
                        separation(&own, &other, self.heading).distance(own.radius, other.radius),
                    )
                },
                direction: self.direction_to_bug(&bug),
                color: bug.color().clone(),
                relative_radius: relative(noneg_float(bug.reach()), reach),
                shape: bug.body_shape(),
                decoration: bug.decoration(),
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
            nearest_food,
            nearest_bug,
        };

        let brain_output = self.brain.proceed(&brain_input);

        // with Kleiber's law rates grow slower than tissue
        let size = self.metabolic_size(env.rules());
        self.step_seconds = t.unwrap();

        /* bio reactor */
        for (i, recipe) in RECIPES.iter().enumerate() {
            let units = brain_output.recipe_rates[i]
                * self.phenotype.enzymes[i]
                * RECIPE_RATE_PER_SIZE
                * size
                * t;
            let done = recipe.run(&mut self.body.resources, units);
            log.recipe_units[i] = done.unwrap();
            log.heat += (done * RECIPE_HEAT_PER_UNIT[i]).unwrap();
        }

        /* basal metabolism. What can't be paid with ATP is burned from growth */
        {
            let upkeep = self.phenotype.upkeep_per_size * size * t;
            log.upkeep += upkeep.unwrap();
            let needed = BASAL_ATP_PER_SIZE * size * t + upkeep;
            let paid_fraction = self.spend_atp(needed, &mut log);
            let burn = STARVATION_GROWTH_RATE * t * NoNeg::wrap(1. - paid_fraction).unwrap();
            let burn = if burn < self.body.growth {
                burn
            } else {
                self.body.growth
            };
            self.body.growth = self.body.growth.limited_sub(burn);
            self.refresh_dimensions();
            log.starvation += burn.unwrap();
            log.heat += burn.unwrap();
        }

        /* rotation: a torque towards the wanted angular velocity (see `physics`) */
        {
            let raw_delta = (self.rotation + brain_output.relative_desired_rotation)
                .signed_distance(self.rotation)
                .radians();

            // the torque (and its ATP) is computed in `integrate`
            self.target_angular_velocity = if raw_delta.abs() > 0.001 {
                sign(raw_delta)
                    * (raw_delta.abs() * ROTATION_GAIN)
                        .min(brain_output.rotation_velocity.unwrap().radians())
            } else {
                0.
            };
        }

        /* motion: the thrust (and its ATP) is computed in `integrate` */
        self.target_speed = brain_output.velocity;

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
            self.refresh_dimensions();
            if self.body.growth > self.peak_growth {
                self.peak_growth = self.body.growth;
            }
            log.growth += taken.unwrap();
            log.heat += taken.limited_sub(taken * keep).unwrap();
        }

        /* embryo charging (or reabsorbing) and birth */
        {
            let rate = brain_output.baby_charging_rate;
            let wanted = rate.abs_as_noneg() * EMBRYO_CHARGE_RATE_PER_SIZE * size * t;
            if rate > 0. {
                if self.embryo.is_none() {
                    self.conceive(rng);
                }
                let (spent, heat) = self.charge_embryo(wanted);
                log.embryo += spent.unwrap();
                log.heat += heat.unwrap();
            } else if rate < 0. {
                let (gained, heat) = self.reabsorb_embryo(wanted);
                log.embryo_reabsorbed += gained.unwrap();
                log.heat += heat.unwrap();
            }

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

        /* eating and draining: what touches the hit box during the physics pass */
        self.eat_budget = Resource::ALL
            .into_iter()
            .map(|r| {
                (
                    r,
                    self.phenotype.consumption[r.index()] * EAT_CAPACITY_PER_SIZE * size * t,
                )
            })
            .collect();
        self.drain_budget = brain_output.drain_rate
            * self.phenotype.drain_strength
            * DRAIN_RATE_PER_SIZE
            * size
            * t;

        /* waste and overflow */
        {
            let capacity = self.capacity();
            for r in Resource::ALL {
                let threshold = capacity
                    * effective_waste_threshold(
                        self.phenotype.waste_threshold[r.index()],
                        brain_output.expel_rate,
                    );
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
            // every resource is dropped as its own pellet
            if self.expelled.total() >= self.pellet_size() {
                let expelled = self.expelled.take_all();
                // behind the bug, so it doesn't have to push its own pellets away
                let behind = V2::from(self.position)
                    - self.heading * (self.half_length() + food_radius(expelled.total()).unwrap());
                requests.extend(
                    FoodCreateInfo::split(behind.into(), &expelled, Some(self.id), self.rotation)
                        .into_iter()
                        .map(EnvironmentRequest::PlaceFood),
                );
            }
        }

        /* per step amounts into per second rates */
        {
            let s = dt.as_secs_f64() as Float;
            let per_second = noneg_float(1. / s);
            log.recipe_units = log.recipe_units.map(|x| x / s);
            log.intake = log.intake.scaled(per_second);
            log.expelled = log.expelled.scaled(per_second);
            log.growth /= s;
            log.embryo /= s;
            log.embryo_reabsorbed /= s;
            log.atp_spent /= s;
            log.upkeep /= s;
            log.starvation /= s;
            log.heat /= s;
        }
        self.last_reactor_log = log;

        // the allocation is reused: the input changes every step
        match &mut self.last_brain_input {
            Some(b) => **b = brain_input,
            None => self.last_brain_input = Some(Box::new(brain_input)),
        }

        if self.body.growth < self.min_growth() {
            requests.push(EnvironmentRequest::Suicide);
        }
    }
}

/// Index of the largest value (the first one on ties).
fn argmax(values: &[Float]) -> usize {
    values
        .iter()
        .enumerate()
        .fold((0, Float::NEG_INFINITY), |best, (i, v)| {
            if *v > best.1 {
                (i, *v)
            } else {
                best
            }
        })
        .0
}

/// Waste threshold (fraction of capacity) of a resource with gene threshold `gene` when the
/// net's expel output is `expel` (0..=1). Genes decide which resources are waste: a gene
/// threshold >= 1 means "never expel" regardless of the net. The net decides how eagerly:
/// the threshold of waste resources is scaled by `1 - expel`.
fn effective_waste_threshold(gene: NoNeg<Float>, expel: NoNeg<Float>) -> NoNeg<Float> {
    if gene >= noneg_float(1.) {
        gene
    } else {
        gene * noneg_float(1.).limited_sub(expel)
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
    use rand::SeedableRng as _;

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

    /// Grown bug with all body genes 1, carrying an embryo with `embryo` body.
    fn bug_with_embryo(resources: ResourceMap, embryo: Body) -> Bug<()> {
        let chromosome = Chromosome {
            genes: vec![1.; genome::LEN],
        };
        let mut bug = Bug::give_birth(
            &mut 0,
            SpeciesTags::default(),
            chromosome.clone(),
            (0., 0.).into(),
            Angle::from_radians(0.),
            Body {
                growth: noneg_float(10.),
                resources,
            },
            (),
        );
        bug.embryo = Some(Embryo {
            chromosome,
            body: embryo,
            twins: 1,
            twin_growth: noneg_float(5.),
        });
        bug
    }

    #[test]
    fn reabsorbing_embryo_returns_resources_with_heat_loss() {
        let mut bug = bug_with_embryo(
            Default::default(),
            Body {
                growth: noneg_float(2.),
                resources: ResourceMap::single(Resource::Sugar, noneg_float(2.)),
            },
        );
        let (gained, heat) = bug.reabsorb_embryo(noneg_float(1.));
        let keep = 1. - EMBRYO_CHARGE_LOSS;
        assert!((gained.unwrap() - keep).abs() < 1e-9);
        assert!((heat.unwrap() - (1. - keep)).abs() < 1e-9);
        // taken proportionally: half from growth (as protein), half from sugar
        assert!((bug.resources()[Resource::Protein].unwrap() - 0.5 * keep).abs() < 1e-9);
        assert!((bug.resources()[Resource::Sugar].unwrap() - 0.5 * keep).abs() < 1e-9);
        let embryo = bug.embryo().unwrap().body();
        assert!((embryo.total().unwrap() - 3.).abs() < 1e-9);
    }

    #[test]
    fn reabsorbing_respects_parent_capacity_and_aborts_empty_embryo() {
        let capacity = capacity_of_growth(noneg_float(10.));
        // room for 0.9 more, which is what 1 reabsorbed gives after heat loss
        let mut bug = bug_with_embryo(
            ResourceMap::single(Resource::Atp, capacity.limited_sub(noneg_float(0.9))),
            Body {
                growth: noneg_float(0.5),
                resources: ResourceMap::single(Resource::Sugar, noneg_float(1.5)),
            },
        );
        bug.reabsorb_embryo(noneg_float(100.));
        assert!(bug.resources().total().unwrap() <= capacity.unwrap() + 1e-5);
        let left = bug.embryo().unwrap().body().total().unwrap();
        assert!(
            (left - 1.).abs() < 1e-5,
            "what doesn't fit stays in the embryo: {left}"
        );

        let mut bug = bug_with_embryo(
            Default::default(),
            Body {
                growth: noneg_float(0.5),
                resources: ResourceMap::single(Resource::Sugar, noneg_float(0.5)),
            },
        );
        bug.reabsorb_embryo(noneg_float(100.));
        assert!(bug.embryo().is_none(), "emptied embryo is aborted");
        assert!((bug.resources().total().unwrap() - (1. - EMBRYO_CHARGE_LOSS)).abs() < 1e-9);
    }

    #[test]
    fn negative_ability_genes_disable_abilities_and_cost_nothing() {
        let mut genes = vec![1.; genome::LEN];
        for i in body::ENZYME.chain(body::CONSUMPTION) {
            genes[i] = -0.7;
        }
        genes[body::DRAIN] = -0.7;
        // the sign of other genes doesn't matter
        genes[body::SIZE] = -1.;
        let p = Phenotype::from_genes(&genes);
        assert!(p.enzymes.iter().all(|x| *x == noneg_float(0.)));
        assert!(p.consumption.iter().all(|x| *x == noneg_float(0.)));
        assert_eq!(p.drain_strength, noneg_float(0.));
        assert_eq!(p.upkeep_per_size, noneg_float(0.));
        assert_eq!(p.max_growth, GROWTH_PER_SIZE);

        genes[body::enzyme(0)] = 0.5;
        let p = Phenotype::from_genes(&genes);
        assert_eq!(p.enzymes[0], noneg_float(0.5));
        assert!((p.upkeep_per_size.unwrap() - 0.5 * ENZYME_UPKEEP.unwrap()).abs() < 1e-12);
    }

    #[test]
    fn expel_output_scales_only_waste_thresholds() {
        let t = |gene, expel| effective_waste_threshold(noneg_float(gene), noneg_float(expel));
        // genes alone
        assert_eq!(t(0.4, 0.), noneg_float(0.4));
        // the net makes waste go earlier
        assert_eq!(t(0.4, 0.5), noneg_float(0.2));
        assert_eq!(t(0.4, 1.), noneg_float(0.));
        // resources genes don't mark as waste are never expelled
        assert_eq!(t(1., 1.), noneg_float(1.));
        assert_eq!(t(2.5, 1.), noneg_float(2.5));
    }

    #[test]
    fn irradiation_takes_effect_immediately() {
        let embryo_body = Body::default();
        let mut bug = bug_with_embryo(Default::default(), embryo_body);
        let before = Phenotype::from_genes(&bug.chromosome.genes);
        let embryo_genes = bug.embryo().unwrap().chromosome.genes.clone();
        let crc = bug.crc();
        let body = *bug.body();

        let mut rng = rand_pcg::Pcg64::seed_from_u64(1);
        bug.irradiate(&mut rng);

        // derived features follow the new chromosome
        let expected = Phenotype::from_genes(&bug.chromosome.genes);
        assert_eq!(bug.phenotype.enzymes, expected.enzymes);
        assert_eq!(bug.phenotype.max_growth, expected.max_growth);
        assert_ne!(bug.phenotype.enzymes, before.enzymes);
        assert_ne!(bug.crc(), crc);
        assert_eq!(bug.crc(), bug.chromosome.genes.iter().sum::<Float>());
        // the embryo is hit too, the body is not
        assert_ne!(bug.embryo().unwrap().chromosome.genes, embryo_genes);
        assert_eq!(*bug.body(), body);
    }

    #[test]
    fn diet_mask_matches_consumption() {
        let mut genes = vec![1.; genome::LEN];
        genes[body::consumption(Resource::Sugar)] = -0.5;
        genes[body::consumption(Resource::Ammonia)] = 0.;
        let p = Phenotype::from_genes(&genes);
        for r in Resource::ALL {
            let by_mask = (1 << r.index()) & p.diet_mask != 0;
            assert_eq!(by_mask, p.consumption[r.index()] > noneg_float(0.), "{r:?}");
        }
    }

    /// A bug of max growth `size_gene * 10` and `fill` of its capacity (sugar), wanting to turn
    /// at `wanted` rad/s, plenty of ATP. Returns ATP spent and the angular velocities per step.
    fn turn(
        size_gene: Float,
        fill: Float,
        shape: BodyShape,
        wanted: Float,
        dt: Float,
        steps: usize,
    ) -> (Float, Vec<Float>) {
        turn_with_aspect(size_gene, fill, shape, 0., wanted, dt, steps)
    }

    fn turn_with_aspect(
        size_gene: Float,
        fill: Float,
        shape: BodyShape,
        aspect_gene: Float,
        wanted: Float,
        dt: Float,
        steps: usize,
    ) -> (Float, Vec<Float>) {
        let mut genes = vec![0.; genome::LEN];
        genes[body::SIZE] = size_gene;
        genes[body::SHAPE.start + shape.index()] = 1.;
        genes[body::ASPECT] = aspect_gene;
        let growth = noneg_float(size_gene * 10.);
        let capacity = capacity_of_growth(growth);
        let mut bug = Bug::give_birth(
            &mut 0,
            SpeciesTags::default(),
            Chromosome { genes },
            (0., 0.).into(),
            Angle::from_radians(0.),
            Body {
                growth,
                resources: [
                    (Resource::Atp, capacity * noneg_float(0.01)),
                    (Resource::Sugar, capacity * noneg_float(fill)),
                ]
                .into_iter()
                .collect(),
            },
            (),
        );
        let atp = bug.resources()[Resource::Atp];
        let mut velocities = vec![];
        for _ in 0..steps {
            bug.target_angular_velocity = wanted;
            bug.integrate(dt);
            velocities.push(bug.angular_velocity());
        }
        (
            atp.unwrap() - bug.resources()[Resource::Atp].unwrap(),
            velocities,
        )
    }

    #[test]
    fn turning_costs_grow_with_size_mass_and_length() {
        let cost = |size, fill, shape| turn(size, fill, shape, 1., 1. / 30., 30).0;
        let small = cost(0.5, 0., BodyShape::Capsule);
        let big = cost(1., 0., BodyShape::Capsule);
        // the volume grows with growth, so lengths with its cube root: the drag torque (and the
        // cost) grows with growth
        assert!(big > small * 1.8, "{small} {big}");
        assert!(
            cost(1., 0.8, BodyShape::Capsule) > big,
            "a full bug is heavier"
        );
        // protein pays for area: at equal area, elongated bodies turn harder than round ones
        let with_aspect =
            |gene| turn_with_aspect(1., 0., BodyShape::RoundedRect, gene, 1., 1. / 30., 30).0;
        assert!(with_aspect(-2.) > 2. * with_aspect(0.));
        assert!(with_aspect(2.) > 2. * with_aspect(0.));
        // everybody reaches the wanted angular velocity
        for (size, fill) in [(0.5, 0.), (1., 0.8)] {
            let (_, w) = turn(size, fill, BodyShape::Capsule, 1., 1. / 30., 60);
            assert!((w.last().unwrap() - 1.).abs() < 0.01, "{w:?}");
        }
    }

    #[test]
    fn turning_does_not_overshoot_with_long_steps() {
        for dt in [1. / 30., 0.5, 2.] {
            let (_, w) = turn(1., 0.8, BodyShape::Hexagon, 2., dt, 20);
            assert!(w.windows(2).all(|p| p[1] >= p[0] - 1e-9), "{dt}: {w:?}");
            assert!(w.iter().all(|x| *x <= 2. + 1e-9), "{dt}: {w:?}");
        }
    }

    #[test]
    fn kleiber_rule_scales_metabolic_rates() {
        let mut bug = bug_with_embryo(Default::default(), Body::default());
        bug.body.growth = noneg_float(2.5);
        let size = bug.size().unwrap();
        assert_eq!(size, 0.25);
        assert_eq!(bug.metabolic_size(&Rules::default()).unwrap(), size);
        let kleiber = bug
            .metabolic_size(&Rules {
                kleiber: true,
                ..Default::default()
            })
            .unwrap();
        assert!((kleiber - size.powf(KLEIBER_EXPONENT)).abs() < 1e-12);
    }

    #[test]
    fn largest_shape_gene_picks_the_shape() {
        let mut genes = vec![0.; genome::LEN];
        assert_eq!(Phenotype::from_genes(&genes).body_shape, BodyShape::Capsule);
        genes[body::SHAPE.start + BodyShape::Hexagon.index()] = 0.5;
        genes[body::SHAPE.start + BodyShape::Diamond.index()] = -2.;
        assert_eq!(Phenotype::from_genes(&genes).body_shape, BodyShape::Hexagon);
    }

    #[test]
    fn bug_dies_below_half_of_peak_growth() {
        let mut bug = bug_with_embryo(Default::default(), Body::default());
        // grown to 10: the floor is 5
        assert_eq!(bug.peak_growth(), noneg_float(10.));
        assert_eq!(bug.min_growth(), noneg_float(5.));
        // shrinking (e.g. starvation or drain) doesn't lower the peak
        bug.body.growth = noneg_float(5.5);
        assert_eq!(bug.min_growth(), noneg_float(5.));
        assert!(bug.body.growth >= bug.min_growth());
        bug.body.growth = noneg_float(4.9);
        assert!(
            bug.body.growth < bug.min_growth(),
            "below half of the peak: dies"
        );
    }

    #[test]
    fn saves_without_peak_growth_use_current_growth() {
        let mut bug = bug_with_embryo(Default::default(), Body::default());
        bug.body.growth = noneg_float(7.);
        let mut json: serde_json::Value = serde_json::to_value(&bug).unwrap();
        json.as_object_mut().unwrap().remove("peak_growth");
        let loaded: Bug<()> = serde_json::from_value(json).unwrap();
        assert_eq!(loaded.peak_growth(), noneg_float(7.));

        // and a saved peak is kept
        let json = serde_json::to_value(&bug).unwrap();
        let loaded: Bug<()> = serde_json::from_value(json).unwrap();
        assert_eq!(loaded.peak_growth(), noneg_float(10.));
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
