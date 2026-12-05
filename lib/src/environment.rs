mod physics_pass;

use crate::utils::float_consts::PI;

use std::{
    cell::{Cell, Ref, RefCell, RefMut},
    collections::BTreeSet,
    ops::Deref,
    rc::Rc,
    time::Duration,
};

use crate::{
    brain,
    bug::{Body, Bug},
    chunk::{ChunkIndex, ChunkedVec, Position, RawChunkIndex},
    food_source::{FoodSource, FoodSourceShape},
    genome,
    math::{noneg_float, Angle, DeltaAngle, NoNeg, Point, Rect},
    physics,
    range::Range,
    resources::{recipe, Resource, ResourceMap},
    shape::V2,
    species::{Correspondence, Member as _, Method, Speciation, SpeciesId, SpeciesTags},
    time_point::TimePoint,
    utils::Float,
};
use chromosome::Chromosome;
use rand::{distr::uniform::SampleRange, rand_core, Rng, RngCore, SeedableRng};
use rand_pcg::Pcg64;
use serde::{Deserialize, Serialize};

/// A food item. It consists of a single resource, so food of the same resource can merge.
#[derive(Debug, Serialize, Deserialize)]
pub struct Food {
    id: usize,
    position: Point<Float>,
    resource: Resource,
    amount: NoNeg<Float>,
    /// Cached [`food_radius`] of `amount`.
    radius: NoNeg<Float>,
    /// Bug which expelled this food. It never sees or eats it.
    emitter: Option<usize>,
    #[serde(default)]
    velocity: V2,
    /// Awake food moves and is checked for collisions with all food. Sleeping food is only
    /// checked against moving objects.
    #[serde(default)]
    awake: bool,
    /// Moved by a collision during the current step.
    #[serde(skip)]
    touched: bool,
}

/// Radius of a food item made of `amount` of resources.
pub fn food_radius(amount: NoNeg<Float>) -> NoNeg<Float> {
    (amount / noneg_float(PI)).sqrt() * noneg_float(5.)
}

impl Food {
    pub fn position(&self) -> Point<Float> {
        self.position
    }

    pub fn resource(&self) -> Resource {
        self.resource
    }

    pub fn amount(&self) -> NoNeg<Float> {
        self.amount
    }

    pub fn emitter(&self) -> Option<usize> {
        self.emitter
    }

    pub fn radius(&self) -> NoNeg<Float> {
        self.radius
    }

    fn set_amount(&mut self, amount: NoNeg<Float>) {
        self.amount = amount;
        self.radius = food_radius(amount);
    }

    pub fn velocity(&self) -> V2 {
        self.velocity
    }

    pub fn is_awake(&self) -> bool {
        self.awake
    }

    pub(crate) fn mass(&self) -> Float {
        self.amount.unwrap().max(physics::MIN_MASS)
    }

    /// Glides for `dt` seconds, slowed down by drag.
    pub(crate) fn integrate(&mut self, dt: Float) {
        let k = physics::FOOD_DRAG_PER_RADIUS * self.radius().unwrap() / self.mass();
        let (velocity, displacement) = physics::relax(self.velocity, V2::ZERO, k, dt);
        self.velocity = velocity;
        self.position = (V2::from(self.position) + displacement).into();
    }

    /// Removes up to `amount`. Returns how much was removed.
    pub(crate) fn take(&mut self, amount: NoNeg<Float>) -> NoNeg<Float> {
        let taken = if amount < self.amount {
            amount
        } else {
            self.amount
        };
        self.set_amount(self.amount.limited_sub(taken));
        taken
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.amount == noneg_float(0.)
    }

    pub(crate) fn new(next_id: &mut usize, create_info: FoodCreateInfo) -> Self {
        *next_id += 1;
        Self {
            id: *next_id - 1,
            position: create_info.position,
            resource: create_info.resource,
            amount: create_info.amount,
            radius: food_radius(create_info.amount),
            emitter: create_info.emitter,
            velocity: V2::ZERO,
            // new food is checked for overlaps with its neighbours once
            awake: true,
            touched: false,
        }
    }

    pub fn generate_vec<R: RngCore, RR: SampleRange<Float> + Clone>(
        next_id: &mut usize,
        rng: &mut R,
        x_range: RR,
        y_range: RR,
        e_range: RR,
        count: usize,
    ) -> Vec<Self> {
        FoodCreateInfo::generate_vec(rng, x_range, y_range, e_range, count)
            .into_iter()
            .map(|x| Self::new(next_id, x))
            .collect()
    }
}

impl Position for Food {
    fn position(&self) -> Point<Float> {
        self.position
    }

    fn extent(&self) -> Float {
        self.radius.unwrap()
    }

    fn kinds(&self) -> u32 {
        1 << self.resource.index()
    }
}

impl Position for &Food {
    fn position(&self) -> Point<Float> {
        self.position
    }
}

#[derive(Clone)]
pub struct FoodCreateInfo {
    pub position: Point<Float>,
    pub resource: Resource,
    pub amount: NoNeg<Float>,
    pub emitter: Option<usize>,
}

impl FoodCreateInfo {
    /// Food made of hydrocarbon, like the one food sources generate.
    pub fn hydrocarbon(position: Point<Float>, amount: NoNeg<Float>) -> Self {
        Self {
            position,
            resource: Resource::Hydrocarbon,
            amount,
            emitter: None,
        }
    }

    /// One food item per resource present in `resources`, placed around `center`: on a circle
    /// just wide enough for the items not to overlap each other (a single item is placed at
    /// `center`). The direction of the first item is `phase`.
    pub fn split(
        center: Point<Float>,
        resources: &ResourceMap,
        emitter: Option<usize>,
        phase: Angle<Float>,
    ) -> Vec<Self> {
        let items: Vec<_> = resources
            .iter()
            .filter(|(_, a)| *a > noneg_float(0.))
            .collect();
        let n = items.len();
        // the circle through the item centers is long enough for all diameters side by side
        let circumference: Float = items
            .iter()
            .map(|(_, a)| food_radius(*a).unwrap() * 2.)
            .sum();
        let ring = if n > 1 { circumference / (2. * PI) } else { 0. };
        items
            .into_iter()
            .enumerate()
            .map(|(i, (resource, amount))| {
                let angle = phase.radians() + 2. * PI * i as Float / n.max(1) as Float;
                Self {
                    position: (
                        center.x() + ring * angle.cos(),
                        center.y() + ring * angle.sin(),
                    )
                        .into(),
                    resource,
                    amount,
                    emitter,
                }
            })
            .collect()
    }

    pub(crate) fn generate<R: RngCore, RR: SampleRange<Float>>(
        rng: &mut R,
        x_range: RR,
        y_range: RR,
        e_range: RR,
    ) -> Self {
        Self::hydrocarbon(
            (rng.random_range(x_range), rng.random_range(y_range)).into(),
            NoNeg::wrap(rng.random_range(e_range)).unwrap(),
        )
    }

    /// Hydrocarbon food with amounts sampled from `e_range`.
    pub fn generate_vec<R: RngCore, RR: SampleRange<Float> + Clone>(
        rng: &mut R,
        x_range: RR,
        y_range: RR,
        e_range: RR,
        count: usize,
    ) -> Vec<Self> {
        (0..count)
            .map(|_| Self::generate(rng, x_range.clone(), y_range.clone(), e_range.clone()))
            .collect()
    }

    pub(crate) fn create(self, next_id: &mut usize) -> Food {
        Food::new(next_id, self)
    }
}

/// Optional rules of a world, chosen when it is created.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Rules {
    /// Metabolic rates grow with `size^0.75` instead of the size (Kleiber's law, see
    /// `bug::physiology::KLEIBER_EXPONENT`): per unit of tissue small bugs live faster.
    #[serde(default)]
    pub kleiber: bool,
    /// Food of the same resource closer than this fraction of the average radius attracts, so
    /// it tends to merge (see [`physics::FOOD_ATTRACTION_RANGE`], the default). Attraction acts
    /// when one of the items is awake (just placed, moving or touched): every item is checked
    /// against its neighbours when placed, but two items resting before they were within range
    /// never attract.
    #[serde(default = "default_food_attraction_range")]
    pub food_attraction_range: Float,
    /// How the pull between food items changes with their distance within the range.
    #[serde(default)]
    pub food_attraction_falloff: AttractionFalloff,
}

/// How food attraction changes with the distance between the centers of two items (within the
/// attraction range). At contact it is [`physics::FOOD_ATTRACTION`] either way.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum AttractionFalloff {
    /// Falls off with the inverse square of the distance.
    #[default]
    InverseSquare,
    /// The same over the whole range.
    Constant,
}

impl std::fmt::Display for AttractionFalloff {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::InverseSquare => "inverse-square",
            Self::Constant => "constant",
        })
    }
}

impl std::str::FromStr for AttractionFalloff {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "inverse-square" => Ok(Self::InverseSquare),
            "constant" => Ok(Self::Constant),
            _ => Err(format!("{s}: expected inverse-square or constant")),
        }
    }
}

fn default_food_attraction_range() -> Float {
    physics::FOOD_ATTRACTION_RANGE
}

impl Default for Rules {
    fn default() -> Self {
        Self {
            kleiber: false,
            food_attraction_range: physics::FOOD_ATTRACTION_RANGE,
            food_attraction_falloff: AttractionFalloff::InverseSquare,
        }
    }
}

pub struct BugCreateInfo {
    pub chromosome: Chromosome<Float>,
    pub position: Point<Float>,
    pub rotation: Angle<Float>,
}

impl BugCreateInfo {
    pub(crate) fn generate<R: RngCore, RR: SampleRange<Float> + Clone>(
        rng: &mut R,
        g_range: RR,
        x_range: RR,
        y_range: RR,
        r_range: RR,
    ) -> Self {
        Self {
            chromosome: Chromosome::new_random(genome::LEN, g_range, rng),
            position: (rng.random_range(x_range), rng.random_range(y_range)).into(),
            rotation: Angle::from_radians(rng.random_range(r_range)),
        }
    }

    pub fn generate_vec<R: RngCore, RR: SampleRange<Float> + Clone>(
        rng: &mut R,
        g_range: RR,
        x_range: RR,
        y_range: RR,
        r_range: RR,
        count: usize,
    ) -> Vec<Self> {
        (0..count)
            .map(|_| {
                Self::generate(
                    rng,
                    g_range.clone(),
                    x_range.clone(),
                    y_range.clone(),
                    r_range.clone(),
                )
            })
            .collect()
    }
}

pub struct FoodSourceCreateInfo {
    pub position: Point<Float>,
    pub shape: FoodSourceShape,
    pub amount_range: Range<Float>,
    pub spawn_interval: Duration,
}

impl FoodSourceCreateInfo {
    pub(crate) fn create<T>(self, last_food_creation_instant: T) -> FoodSource<T> {
        FoodSource::new(
            self.position,
            self.shape,
            self.amount_range,
            self.spawn_interval,
            last_food_creation_instant,
        )
    }
}

/// Chromosome of a hand made founder: brain genes are zero except `brain` and
/// [`founder_metabolism`] (absolute gene index, value), body genes are [`founder_body`].
fn founder_chromosome(brain: &[(usize, Float)]) -> Chromosome<Float> {
    let mut genes = vec![0.; genome::LEN];
    founder_body(&mut genes);
    for (index, value) in founder_metabolism().iter().chain(brain) {
        assert!(genome::BRAIN.contains(index));
        genes[*index] = *value;
    }
    Chromosome { genes }
}

/// Founders eat hydrocarbon and remains of other bugs, digest and ferment them, make protein
/// and expel acetate and ammonia (which nobody uses yet: a niche for mutants).
fn founder_body(genes: &mut [Float]) {
    use genome::body;
    use Resource::*;
    genes[body::MAX_AGE] = 1.;
    genes[body::SIZE] = 1.;
    genes[body::BABY_CHARGE_CAPACITY_PER_SIZE] = 1.;
    genes[body::VISION_RANGE] = 1.;
    genes[body::COLOR].fill(1.);
    genes[body::NEWBORN_SIZE] = 1.;
    genes[body::EMBRYO_GROWTH_SHARE] = 0.5;
    for r in [Sugar, Atp] {
        genes[body::provision(r)] = 1.;
    }
    for r in [Hydrocarbon, Sugar, Atp, Protein] {
        genes[body::consumption(r)] = 1.;
    }
    for r in Resource::ALL {
        genes[body::waste_threshold(r)] = if matches!(r, Acetate | Ammonia) {
            0.
        } else {
            2.
        };
    }
    for recipe in [
        recipe::DIGESTION,
        recipe::FERMENTATION,
        recipe::PROTEIN_SYNTHESIS,
    ] {
        genes[body::enzyme(recipe)] = 1.;
    }
    genes[body::DRAIN] = 0.;
    genes[body::SHAPE.start + crate::shape::BodyShape::Capsule.index()] = 1.;
    genes[body::DECORATION.start + crate::shape::Decoration::None.index()] = 1.;
    // half as wide as long
    genes[body::ASPECT] = -1.;
}

/// Brain genes making founders turn towards visible food and slow down (but keep moving) near it.
fn founder_locomotion() -> Vec<(usize, Float)> {
    use brain::{input, output};
    vec![
        (genome::brain_l0_weight(1, input::FOOD_DIRECTION), 2.),
        (genome::brain_l0_weight(2, input::FOOD_DISTANCE), 2.),
        (genome::brain_l1_weight(output::VELOCITY, 2), 2.),
        // keep moving when close: food is eaten only when touched
        (genome::brain_l1_bias(output::VELOCITY), -0.5),
        (genome::brain_l1_weight(output::DESIRED_ROTATION, 1), 2.),
        (genome::brain_l1_weight(output::ROTATION_VELOCITY, 2), -2.),
        (genome::brain_l1_bias(output::ROTATION_VELOCITY), 1.),
    ]
}

/// Brain genes regulating metabolism of founders:
/// - digestion always runs,
/// - fermentation runs when ATP is low, protein synthesis when there is spare ATP,
/// - growth investment runs when there is protein,
/// - embryo charging runs when the bug is almost grown up.
fn founder_metabolism() -> Vec<(usize, Float)> {
    use brain::{input, output};
    const GROWN_NEURON: usize = 13;
    const ATP_NEURON: usize = 14;
    const PROTEIN_NEURON: usize = 15;
    // Note: biases are subtracted (they are thresholds), see `brain::GENES_LEN`.
    vec![
        (
            genome::brain_l1_bias(output::recipe_rate(recipe::DIGESTION)),
            -3.,
        ),
        // Acetate oxidation is wired, but founders lack the enzyme: one mutation away
        (
            genome::brain_l1_bias(output::recipe_rate(recipe::ACETATE_OXIDATION)),
            -2.,
        ),
        // fermentation runs when ATP is low
        (
            genome::brain_l1_bias(output::recipe_rate(recipe::FERMENTATION)),
            -1.,
        ),
        (
            genome::brain_l1_weight(output::recipe_rate(recipe::FERMENTATION), ATP_NEURON),
            -3.,
        ),
        (
            genome::brain_l0_weight(ATP_NEURON, input::resource_fill(Resource::Atp)),
            40.,
        ),
        (genome::brain_l0_bias(ATP_NEURON), 1.),
        (
            genome::brain_l1_weight(output::recipe_rate(recipe::PROTEIN_SYNTHESIS), ATP_NEURON),
            3.,
        ),
        (
            genome::brain_l0_weight(PROTEIN_NEURON, input::resource_fill(Resource::Protein)),
            40.,
        ),
        (
            genome::brain_l1_weight(output::GROWTH_RATE, PROTEIN_NEURON),
            3.,
        ),
        // embryo charging starts when the bug is almost grown up
        (
            genome::brain_l0_weight(GROWN_NEURON, input::GROWTH_FILL),
            10.,
        ),
        (genome::brain_l0_bias(GROWN_NEURON), 8.),
        (
            genome::brain_l1_weight(output::BABY_CHARGING_RATE, GROWN_NEURON),
            3.,
        ),
    ]
}

/// Vision arc check of the nearest searches, precomputed once per search.
///
/// A circle is seen if it overlaps the vision cone (apex at the bug, axis along the vision
/// rotation, half angle `half_arc`): either its center is within the cone, or it reaches over
/// one of the two edges of the cone. Tested with dot and cross products of vectors computed once
/// per search, so items need no trigonometry (it was an `atan2`, an `asin` and angle
/// normalizations per item). The same test as "the direction to the center is within the arc
/// widened by `asin(radius / distance)` on each side", up to rounding at the very edge.
struct VisionTest {
    position: Point<Float>,
    vision_rotation: Angle<Float>,
    half_arc: Float,
    /// Computed on the first test: many searches test no item at all.
    cone: std::cell::OnceCell<VisionCone>,
}

struct VisionCone {
    /// Unit vector along the vision rotation.
    axis: V2,
    cos_half_arc: Float,
    /// Unit vectors along the edges of the arc.
    edges: [V2; 2],
}

impl VisionTest {
    fn new(
        position: Point<Float>,
        vision_rotation: Angle<Float>,
        vision_half_arc: DeltaAngle<NoNeg<Float>>,
    ) -> Self {
        Self {
            position,
            vision_rotation,
            half_arc: vision_half_arc.unwrap().radians(),
            cone: std::cell::OnceCell::new(),
        }
    }

    fn cone(&self) -> &VisionCone {
        self.cone.get_or_init(|| {
            let axis = V2::new(self.vision_rotation.cos(), self.vision_rotation.sin());
            let (sin, cos) = self.half_arc.sin_cos();
            VisionCone {
                axis,
                cos_half_arc: cos,
                edges: [axis.rotated(cos, -sin), axis.rotated(cos, sin)],
            }
        })
    }

    /// Whether any part of a circle at `other` of `radius` is within the vision arc.
    #[inline]
    fn in_arc(&self, other: Point<Float>, radius: Float) -> bool {
        if self.half_arc >= PI {
            return true;
        }
        let to_other = V2::from(other) - V2::from(self.position);
        let distance = to_other.len();
        if distance <= radius {
            return true;
        }
        let cone = self.cone();
        // the center is within the cone: the angle to the axis is at most the half arc
        if to_other.dot(cone.axis) >= distance * cone.cos_half_arc {
            return true;
        }
        // the circle reaches over an edge (a ray from the apex): it is ahead of the apex along
        // the edge, and the edge passes within `radius` of its center
        radius > 0.
            && cone
                .edges
                .iter()
                .any(|e| to_other.dot(*e) >= 0. && e.cross(to_other).abs() <= radius)
    }
}

pub(crate) enum EnvironmentRequest {
    Suicide,
    GiveBirth {
        parent_species: SpeciesTags,
        chromosome: Chromosome<Float>,
        position: Point<Float>,
        rotation: Angle<Float>,
        twins: usize,
        /// Body of each twin.
        body: Body,
    },
    PlaceFood(FoodCreateInfo),
}

/// Side of a food chunk. Small, because collisions query food around every moving object.
pub const FOOD_CHUNK_SIZE: usize = 64;
/// Side of a bug chunk.
pub const BUG_CHUNK_SIZE: usize = 256;

type FoodChunkedVec = ChunkedVec<Food, FOOD_CHUNK_SIZE, FOOD_CHUNK_SIZE>;
type BugsChunkedVec<T> = ChunkedVec<StoredBug<T>, BUG_CHUNK_SIZE, BUG_CHUNK_SIZE>;

/// A bug in the bug chunks: the bug and a copy of its position.
///
/// Searches read the positions of many bugs: every bug in the chunks around the searcher, for
/// every bug, every step. Read through the `Rc`, each one is a cache miss (a bug is a separate,
/// big allocation) and a borrow check, while the copies lie next to each other in the chunk.
/// The copy must be updated whenever the bug moves: in the decision loop right after the bug's
/// own motion, and after the physics pass (collisions).
pub struct StoredBug<T> {
    position: Cell<Point<Float>>,
    bug: Rc<RefCell<Bug<T>>>,
}

impl<T> StoredBug<T> {
    fn new(bug: Rc<RefCell<Bug<T>>>) -> Self {
        let position = Cell::new(bug.borrow().position());
        Self { position, bug }
    }

    pub fn bug(&self) -> &Rc<RefCell<Bug<T>>> {
        &self.bug
    }

    /// Updates the copy of the position: `position` must be the bug's current one.
    fn sync_position(&self, position: Point<Float>) {
        self.position.set(position);
    }
}

impl<T> Deref for StoredBug<T> {
    type Target = Rc<RefCell<Bug<T>>>;

    fn deref(&self) -> &Self::Target {
        &self.bug
    }
}

impl<T> Position for StoredBug<T> {
    fn position(&self) -> Point<Float> {
        self.position.get()
    }
}

/// Saved as the bug alone (the format of saves doesn't change).
impl<T: Serialize> Serialize for StoredBug<T> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.bug.serialize(serializer)
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for StoredBug<T> {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Rc::<RefCell<Bug<T>>>::deserialize(deserializer).map(Self::new)
    }
}

#[derive(Serialize)]
pub struct Environment<T> {
    food: FoodChunkedVec,
    food_sources: Vec<Rc<RefCell<FoodSource<T>>>>,
    bugs: BugsChunkedVec<T>,
    speciation: Speciation<T>,
    creation_time: T,
    now: T,
    next_food_id: usize,
    next_bug_id: usize,
    iteration: usize,
    /// Requests of the current step, kept between steps to reuse its allocation.
    #[serde(skip)]
    request_buffer: Vec<EnvironmentRequest>,
    rules: Rules,
    /// Chunks which may contain awake food.
    #[serde(skip)]
    awake_food_chunks: BTreeSet<RawChunkIndex>,
    /// Food items awake after the last physics pass (counted while putting slow food to sleep).
    #[serde(skip)]
    awake_food_count: usize,
}

impl<'de, T: Deserialize<'de> + Clone> Deserialize<'de> for Environment<T> {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(bound(deserialize = "T: Deserialize<'de>"))]
        struct TmpEnvironment<T> {
            food: FoodChunkedVec,
            food_sources: Vec<Rc<RefCell<FoodSource<T>>>>,
            bugs: BugsChunkedVec<T>,
            /// Missing in saves made before species were introduced.
            #[serde(default)]
            speciation: Speciation<T>,
            creation_time: T,
            now: T,
            next_food_id: usize,
            next_bug_id: usize,
            iteration: usize,
            /// Missing in saves made before rules were introduced.
            #[serde(default)]
            rules: Rules,
        }

        let mut val = TmpEnvironment::<T>::deserialize(deserializer)?;

        if val.speciation.is_empty() {
            // Legacy save: ancestry is unknown, so all living bugs go into a single root species.
            let mut bugs = val.bugs.iter();
            if let Some(first) = bugs.next() {
                val.speciation
                    .found_lineage(&mut *first.borrow_mut(), &val.creation_time);
                let legacy = first.borrow().species();
                for bug in std::iter::once(first).chain(bugs) {
                    bug.borrow_mut().set_species(legacy);
                    val.speciation.register_birth(legacy);
                }
            }
        }

        let mut result = Self {
            food: val.food,
            food_sources: val.food_sources,
            bugs: val.bugs,
            speciation: val.speciation,
            creation_time: val.creation_time,
            now: val.now,
            next_food_id: val.next_food_id,
            next_bug_id: val.next_bug_id,
            iteration: val.iteration,
            request_buffer: Default::default(),
            rules: val.rules,
            awake_food_chunks: Default::default(),
            awake_food_count: 0,
        };
        result.refresh_food_index();
        Ok(result)
    }
}

impl<T> Environment<T> {
    pub fn new(
        now: T,
        food: Vec<FoodCreateInfo>,
        food_sources: Vec<FoodSourceCreateInfo>,
        bugs: Vec<BugCreateInfo>,
    ) -> Self
    where
        T: Clone,
    {
        let mut next_food_id = 0;

        let food = food
            .into_iter()
            .map(|create_info| create_info.create(&mut next_food_id))
            .collect();
        let food_sources = food_sources
            .into_iter()
            .map(|create_info| Rc::new(RefCell::new(create_info.create(now.clone()))))
            .collect();

        let mut result = Self {
            food,
            food_sources,
            bugs: Default::default(),
            speciation: Default::default(),
            creation_time: now.clone(),
            now,
            next_food_id,
            next_bug_id: 0,
            iteration: 0,
            request_buffer: Default::default(),
            rules: Default::default(),
            awake_food_chunks: Default::default(),
            awake_food_count: 0,
        };
        result.refresh_food_index();

        for create_info in bugs {
            let bug = Bug::give_birth_to_founder(
                &mut result.next_bug_id,
                SpeciesTags::default(),
                create_info.chromosome,
                create_info.position,
                create_info.rotation,
                result.now.clone(),
            );
            result.add_founder(bug);
        }

        result
    }

    pub fn generate<R: RngCore, Range: SampleRange<Float>>(
        now: T,
        rng: &mut R,
        food_sources: Vec<FoodSourceCreateInfo>,
        x_range: Range,
        y_range: Range,
        food_e_range: Range,
        food_count: usize,
        bug_position: Point<Float>,
    ) -> Self
    where
        Range: Clone,
        T: Clone,
    {
        let mut next_food_id = 0;

        let food = Food::generate_vec(
            &mut next_food_id,
            rng,
            x_range,
            y_range,
            food_e_range,
            food_count,
        );
        let food_sources = food_sources
            .into_iter()
            .map(|x| Rc::new(RefCell::new(x.create(now.clone()))))
            .collect();
        let founder_chromosome = founder_chromosome(&founder_locomotion());

        let mut result = Self {
            food: food.into_iter().collect(),
            food_sources,
            bugs: Default::default(),
            speciation: Default::default(),
            creation_time: now.clone(),
            now,
            next_bug_id: 0,
            next_food_id,
            iteration: 0,
            request_buffer: Default::default(),
            rules: Default::default(),
            awake_food_chunks: Default::default(),
            awake_food_count: 0,
        };
        result.refresh_food_index();

        let founder = Bug::give_birth_to_founder(
            &mut result.next_bug_id,
            SpeciesTags::default(),
            founder_chromosome,
            bug_position,
            Angle::from_radians(rng.random_range(0. ..(PI * 2.))),
            result.now.clone(),
        );
        result.add_founder(founder);
        result
    }

    pub fn now(&self) -> &T {
        &self.now
    }

    pub fn creation_time(&self) -> &T {
        &self.creation_time
    }

    pub fn iteration(&self) -> usize {
        self.iteration
    }

    pub fn rules(&self) -> &Rules {
        &self.rules
    }

    /// Changes the rules (meant for a world just created).
    pub fn set_rules(&mut self, rules: Rules) {
        self.rules = rules;
    }

    pub fn proceed<R: RngCore>(&mut self, dt: Duration, rng: &mut R)
    where
        T: TimePoint + Clone,
    {
        self.now += dt;

        enum Requester<T> {
            FoodSource(Rc<RefCell<FoodSource<T>>>),
            Bug(Rc<RefCell<Bug<T>>>),
        }

        impl<T> Requester<T> {
            fn bug_ref<'a>(&'a self) -> Option<RefMut<'a, Bug<T>>> {
                match self {
                    Requester::FoodSource(_) => None,
                    Requester::Bug(rc) => Some(rc.borrow_mut()),
                }
            }
        }

        // All requests go to one buffer reused across steps (no allocation per bug), each
        // requester is stored with the end of its requests in the buffer.
        let mut buffer = std::mem::take(&mut self.request_buffer);
        let mut requesters: Vec<(Requester<T>, usize)> =
            Vec::with_capacity(self.food_sources.len() + self.bugs.len());
        {
            let now = self.now().clone();
            for food_source in &mut self.food_sources {
                buffer.extend(food_source.as_ref().borrow_mut().proceed(&now, rng));
                requesters.push((Requester::FoodSource(food_source.clone()), buffer.len()));
            }
        }
        // every bug decides, then moves right away: each bug (big, so a cache miss) is visited
        // once, and the physics pass gets what it needs about it
        let mut bug_movers = physics_pass::BugMovers::with_capacity(self.bugs.len());
        for b in self.bugs.iter() {
            let mut bug = b.borrow_mut();
            let start = buffer.len();
            let stored_in = BugsChunkedVec::<T>::key_of(bug.position());
            bug.proceed(&self, dt, rng, &mut buffer);
            let dies = buffer[start..]
                .iter()
                .any(|r| matches!(r, EnvironmentRequest::Suicide));
            if !dies {
                bug_movers.push(b, &mut bug, Some(dt.as_secs_f64() as Float), stored_in);
                // bugs deciding later see it where it moved
                b.sync_position(bug.position());
            }
            drop(bug);
            requesters.push((Requester::Bug(b.bug().clone()), buffer.len()));
        }
        let mut newborns = Vec::new();

        let mut all_requests = buffer.drain(..);
        let mut start = 0;
        for (requester, end) in requesters {
            let count = end - start;
            start = end;
            for request in all_requests.by_ref().take(count) {
                match request {
                    EnvironmentRequest::Suicide => {
                        let (position, rotation, id, species, remains) = {
                            let b = requester.bug_ref().unwrap();
                            (b.position(), b.rotation(), b.id(), b.species(), b.remains())
                        };
                        let chunk_found = self
                            .bugs
                            .retain_by_position(position, |x| x.borrow().id() != id);
                        assert!(chunk_found);
                        self.speciation.register_death(species, &self.now);
                        for food in FoodCreateInfo::split(position, &remains, None, rotation) {
                            self.place_food(food);
                        }
                    }
                    EnvironmentRequest::GiveBirth {
                        parent_species,
                        chromosome,
                        position,
                        rotation,
                        twins,
                        body,
                    } => {
                        let mut children: Vec<_> = (0..twins)
                            .map(|_| {
                                Bug::give_birth(
                                    &mut self.next_bug_id,
                                    parent_species,
                                    chromosome.clone(),
                                    position,
                                    rotation,
                                    body,
                                    self.now.clone(),
                                )
                            })
                            .collect();
                        // Twins are genetically identical, so one classification fits all of them.
                        let species = self.speciation.classify_offspring(
                            parent_species,
                            children[0].signature(),
                            children[0].color(),
                            &self.now,
                        );
                        for mut bug in children.drain(..) {
                            bug.set_species(species);
                            newborns.push(self.push_bug(bug));
                        }
                    }
                    EnvironmentRequest::PlaceFood(food_create_info) => {
                        self.place_food(food_create_info)
                    }
                }
            }
        }

        drop(all_requests);
        self.request_buffer = buffer;
        self.proceed_physics_with(dt.as_secs_f64() as Float, bug_movers, newborns);

        if self.speciation.recluster_due(&self.now) {
            let mut members: Vec<_> = self.bugs.iter().map(|b| b.borrow_mut()).collect();
            self.speciation.recluster(&mut members, &self.now);
        }

        self.iteration += 1;
    }

    pub fn find_bug_by_id<'a>(&'a self, id: usize) -> Option<Ref<'a, Bug<T>>> {
        self.bugs
            .iter()
            .find_map(|bug| bug.try_borrow().ok().filter(|bug| bug.id() == id))
    }

    pub fn food(&self) -> impl Iterator<Item = &Food> {
        self.food.iter()
    }

    pub fn food_count(&self) -> usize {
        self.food.len()
    }

    /// Food items which were moving or being pulled after the last step (sleeping food costs
    /// nothing in the physics pass, awake food does).
    pub fn awake_food_count(&self) -> usize {
        self.awake_food_count
    }

    pub(crate) fn find_nearest_food_in_vision_arc(
        &self,
        position: Point<Float>,
        range: NoNeg<Float>,
        vision_rotation: Angle<Float>,
        vision_half_arc: DeltaAngle<NoNeg<Float>>,
        diet_mask: u8,
        filter: impl Fn(&Food) -> bool,
    ) -> Option<(&Food, NoNeg<Float>)> {
        let vision = VisionTest::new(position, vision_rotation, vision_half_arc);
        // food is seen by its edge: chunks without any edible resource are skipped, then the
        // distance is checked by the search first, then the filter, then the arc
        self.food.find_nearest_filter_map(
            position,
            range,
            diet_mask as u32,
            |food| Some((food.position(), food.radius().unwrap())),
            |food| {
                (filter(food) && vision.in_arc(food.position(), food.radius().unwrap()))
                    .then_some(food)
            },
        )
    }

    pub(crate) fn find_nearest_bug_in_vision_arc<'a>(
        &'a self,
        position: Point<Float>,
        range: NoNeg<Float>,
        vision_rotation: Angle<Float>,
        vision_half_arc: DeltaAngle<NoNeg<Float>>,
    ) -> Option<(Ref<'a, Bug<T>>, NoNeg<Float>)> {
        let vision = VisionTest::new(position, vision_rotation, vision_half_arc);
        self.bugs.find_nearest_filter_map(
            position,
            range,
            u32::MAX,
            // Bugs are seen by their centers (bug chunks don't track how far bugs reach). The
            // copies of positions are checked first, so only bugs closer than the best one so
            // far are borrowed; `try_borrow` skips the bug that is searching (mutably borrowed).
            |x| Some((x.position(), 0.)),
            |x| {
                x.try_borrow()
                    .ok()
                    .filter(|other| vision.in_arc(other.position(), 0.))
            },
        )
    }

    pub fn food_sources<'a>(&'a self) -> impl Iterator<Item = Ref<'a, FoodSource<T>>> {
        self.food_sources.iter().map(|x| x.as_ref().borrow())
    }

    pub fn bugs_count(&self) -> usize {
        self.bugs.len()
    }

    pub fn bugs<'a>(&'a self) -> impl Iterator<Item = Ref<'a, Bug<T>>> {
        self.bugs.iter().filter_map(|x| x.try_borrow().ok())
    }

    pub fn irradiate_area<R: rand_core::RngCore>(
        &mut self,
        center: Point<Float>,
        radius: NoNeg<Float>,
        rng: &mut R,
    ) {
        self.bugs
            .iter_mut()
            .filter_map(|x| x.try_borrow_mut().ok())
            .filter(|bug| (center - bug.position()).len() < radius.unwrap())
            .for_each(|mut bug| bug.irradiate(rng));
    }

    pub fn add_food<R: RngCore>(&mut self, center: Point<Float>, rng: &mut R) {
        self.place_food(FoodCreateInfo::hydrocarbon(
            center,
            NoNeg::wrap(rng.random_range((0.)..8.)).unwrap(),
        ));
    }

    /// Adds a food item. It starts awake, so overlaps with its neighbours are resolved.
    fn place_food(&mut self, create_info: FoodCreateInfo) {
        let food = create_info.create(&mut self.next_food_id);
        let key = self.food.push(food);
        self.awake_food_chunks.insert(key);
    }

    /// Recomputes the awake chunks and the food extents from scratch.
    fn refresh_food_index(&mut self) {
        self.awake_food_chunks.clear();
        for (key, items) in self.food.chunks() {
            if items.iter().any(|f| f.awake) {
                self.awake_food_chunks.insert(key);
            }
        }
        self.food.refresh_extents();
    }

    pub fn add_bug<R: RngCore>(&mut self, center: Point<Float>, rng: &mut R)
    where
        T: Clone,
    {
        let chromosome = founder_chromosome(&founder_locomotion());
        let bug = Bug::give_birth_to_founder(
            &mut self.next_bug_id,
            SpeciesTags::default(),
            chromosome,
            center,
            Angle::from_radians(rng.random_range(0. ..(PI * 2.))),
            self.now.clone(),
        );
        self.add_founder(bug);
    }

    /// Adds a bug with unknown ancestry: it starts a new lineage.
    fn add_founder(&mut self, mut bug: Bug<T>)
    where
        T: Clone,
    {
        self.speciation.found_lineage(&mut bug, &self.now);
        self.push_bug(bug);
    }

    /// The only way a bug enters the world after construction, so species populations stay in sync.
    fn push_bug(&mut self, bug: Bug<T>) -> Rc<RefCell<Bug<T>>> {
        self.speciation.register_birth(bug.species());
        let rc = Rc::new(RefCell::new(bug));
        self.bugs.push(StoredBug::new(rc.clone()));
        rc
    }

    pub fn speciation(&self) -> &Speciation<T> {
        &self.speciation
    }

    /// Species of the other speciation method matching species `id` of `method`
    /// (see [`Speciation::corresponding`]).
    pub fn corresponding_species(&self, method: Method, id: SpeciesId) -> Option<Correspondence> {
        self.speciation
            .corresponding(method, id, self.bugs().map(|b| b.species()))
    }

    pub fn food_chunks<'a>(&'a self) -> impl Iterator<Item = (ChunkIndex, &'a [Food])> + 'a {
        self.food.chunks()
    }

    pub fn food_chunks_in_area<'a>(
        &'a self,
        rect: Rect<Float>,
    ) -> impl Iterator<Item = (ChunkIndex, &'a [Food])> + 'a {
        self.food.chunks_in_area(rect)
    }

    pub fn food_chunks_circular_traverse_iter(
        &self,
        position: Point<Float>,
        range: NoNeg<Float>,
    ) -> impl Iterator<Item = (isize, isize)> {
        FoodChunkedVec::circular_traverse_iter(position, range).map(|a| {
            let i: RawChunkIndex = a.into();
            (i.x(), i.y())
        })
    }

    pub fn bug_chunks<'a>(&'a self) -> impl Iterator<Item = (ChunkIndex, &'a [StoredBug<T>])> + 'a {
        self.bugs.chunks()
    }

    pub fn bug_chunks_in_area<'a>(
        &'a self,
        rect: Rect<Float>,
    ) -> impl Iterator<Item = (ChunkIndex, &'a [StoredBug<T>])> + 'a {
        self.bugs.chunks_in_area(rect)
    }

    pub fn bug_chunks_circular_traverse_iter(
        &self,
        position: Point<Float>,
        range: NoNeg<Float>,
    ) -> impl Iterator<Item = (isize, isize)> {
        BugsChunkedVec::<T>::circular_traverse_iter(position, range).map(|a| {
            let i: RawChunkIndex = a.into();
            (i.x(), i.y())
        })
    }

    pub(crate) fn collect_unused_chunks(&mut self) {
        self.bugs.collect_unused_chunks();
        self.food.collect_unused_chunks();
    }
}

#[derive(Serialize, Deserialize)]
#[serde(bound(deserialize = "T: Deserialize<'de> + Clone"))]
pub struct SeededEnvironment<T> {
    env: Environment<T>,
    rng: Pcg64,
}

impl<T> SeededEnvironment<T> {
    pub fn generate<Range: SampleRange<Float>>(
        now: T,
        seed: <Pcg64 as SeedableRng>::Seed,
        food_sources: Vec<FoodSourceCreateInfo>,
        x_range: Range,
        y_range: Range,
        food_e_range: Range,
        food_count: usize,
        bug_position: Point<Float>,
    ) -> Self
    where
        Range: Clone,
        T: Clone,
    {
        let mut rng = Pcg64::from_seed(seed);
        Self {
            env: Environment::generate(
                now,
                &mut rng,
                food_sources,
                x_range,
                y_range,
                food_e_range,
                food_count,
                bug_position,
            ),
            rng,
        }
    }

    pub fn proceed(&mut self, dt: Duration)
    where
        T: TimePoint + Clone,
    {
        self.env.proceed(dt, &mut self.rng);
    }

    pub fn irradiate_area(&mut self, center: Point<Float>, radius: NoNeg<Float>) {
        self.env.irradiate_area(center, radius, &mut self.rng);
    }

    pub fn add_food(&mut self, center: Point<Float>) {
        self.env.add_food(center, &mut self.rng);
    }

    pub fn add_bug(&mut self, center: Point<Float>)
    where
        T: Clone,
    {
        self.env.add_bug(center, &mut self.rng);
    }

    pub fn collect_unused_chunks(&mut self) {
        self.env.collect_unused_chunks();
    }

    /// The same world with other rules (meant for a world just created).
    pub fn with_rules(mut self, rules: Rules) -> Self {
        self.env.set_rules(rules);
        self
    }
}

// Note this impl does not brake SeededEnvironment invariant only if there is no immutable member function in Environment which accepts rng as argument
impl<T> Deref for SeededEnvironment<T> {
    type Target = Environment<T>;

    fn deref(&self) -> &Self::Target {
        &self.env
    }
}

pub mod benchmark_internals {
    use std::{cell::RefCell, rc::Rc};

    use crate::bug::Bug;

    use super::Environment;

    /// The searches every bug makes in a step: the nearest food and the nearest bug, with the
    /// searching bug borrowed mutably (as in a step, so it doesn't find itself). Returns how
    /// many searches found something.
    pub fn nearest_searches_of_all_bugs<T>(env: &Environment<T>) -> usize {
        let mut found = 0;
        for b in env.bugs.iter() {
            let bug = b.borrow_mut();
            found += bug.find_nearest_food_in_vision_arc(env).is_some() as usize;
            found += bug.find_nearest_bug_in_vision_arc(env).is_some() as usize;
        }
        found
    }

    pub fn find_bug_by_id<T>(env: &Environment<T>, id: usize) -> Option<Rc<RefCell<Bug<T>>>> {
        env.bugs
            .iter()
            .find(|b| b.borrow().id() == id)
            .map(|b| b.bug().clone())
    }

    /// The physics pass of a step (motion, collisions, eating, merging).
    pub fn proceed_physics<T>(env: &mut Environment<T>, dt: crate::utils::Float) {
        env.proceed_physics(dt);
        // as a whole step does (some work runs every few steps only)
        env.iteration += 1;
    }

    /// Raw forward pass of a bug's neural net.
    pub fn brain_forward<T>(
        bug: &Bug<T>,
        input: &[crate::utils::Float; crate::brain::INPUT_SIZE],
    ) -> [crate::utils::Float; crate::brain::OUTPUT_SIZE] {
        bug.brain().proceed_raw(input)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    /// The vector arc test agrees with the angle based one (the circle's direction within the
    /// arc widened by `asin(radius / distance)`), except within a hair of the arc's edge.
    #[test]
    fn vision_test_matches_angle_based_test() {
        let mut rng = Pcg64::seed_from_u64(3);
        let mut checked = 0;
        for _ in 0..200_000 {
            let position: Point<Float> =
                (rng.random_range(-50. ..50.), rng.random_range(-50. ..50.)).into();
            let rotation = Angle::from_radians(rng.random_range(0. ..2. * PI));
            let half_arc = rng.random_range(0. ..3.3 as Float);
            let other: Point<Float> = (
                rng.random_range(-200. ..200.),
                rng.random_range(-200. ..200.),
            )
                .into();
            let radius = if rng.random_bool(0.3) {
                0.
            } else {
                rng.random_range(0. ..40.)
            };
            let vision = VisionTest::new(
                position,
                rotation,
                DeltaAngle::from_radians(NoNeg::wrap(half_arc).unwrap()),
            );
            let to_other = other - position;
            let distance = to_other.len();
            // angle between the direction to the circle and the vision axis
            let off_axis = to_other.angle().signed_distance(rotation).radians().abs();
            let reference = half_arc >= PI || distance <= radius || {
                let widen = (radius / distance).asin();
                off_axis <= half_arc + widen
            };
            let edge = half_arc
                + if distance > radius {
                    (radius / distance).asin()
                } else {
                    0.
                };
            if (off_axis - edge).abs() > 1e-3 {
                checked += 1;
                assert_eq!(
                    vision.in_arc(other, radius),
                    reference,
                    "{position:?} {rotation:?} {half_arc} {other:?} {radius}"
                );
            }
        }
        assert!(checked > 190_000);
    }
    use crate::{
        env_presets,
        species::{CorrespondenceBasis, Method, SpeciesId},
        time_point::StaticTimePoint,
    };

    fn assert_species_in_sync<T>(env: &Environment<T>) {
        for method in [Method::Incremental, Method::Clustering] {
            let mut counted: HashMap<SpeciesId, usize> = HashMap::new();
            for bug in env.bugs() {
                *counted.entry(bug.species().get(method)).or_default() += 1;
            }
            let registry = env.speciation().registry(method);
            for (id, count) in &counted {
                let species = registry
                    .get(*id)
                    .expect("living bug in a forgotten species");
                assert_eq!(species.population(), *count, "{method:?} {id}");
            }
            for species in registry.iter() {
                let living = counted.get(&species.id()).copied().unwrap_or(0);
                assert_eq!(species.population(), living, "{method:?} {}", species.id());
                assert_eq!(species.is_extinct(), living == 0);
            }
        }
    }

    /// Signed distance between the collision shapes of two bugs.
    fn collision_distance(a: &Bug<StaticTimePoint>, b: &Bug<StaticTimePoint>) -> Float {
        let (sa, sb) = (a.hit_shape(), b.hit_shape());
        crate::shape::separation(&sa, &sb, V2::new(1., 0.)).distance(
            sa.radius - a.collision_margin(),
            sb.radius - b.collision_margin(),
        )
    }

    #[test]
    fn collisions_push_overlapping_bugs_apart() {
        let bug = |x: Float| BugCreateInfo {
            chromosome: founder_chromosome(&[]),
            position: (x, 0.).into(),
            rotation: Angle::from_radians(0.),
        };
        // twins born at the very same spot must separate too
        let mut env = Environment::new(
            StaticTimePoint::default(),
            vec![],
            vec![],
            vec![bug(0.), bug(3.), bug(3.)],
        );
        let mut rng = Pcg64::seed_from_u64(0);
        for _ in 0..60 {
            env.proceed(Duration::from_millis(1000 / 30), &mut rng);
        }
        let bugs: Vec<_> = env.bugs().collect();
        for i in 0..bugs.len() {
            for j in i + 1..bugs.len() {
                let d = collision_distance(&bugs[i], &bugs[j]);
                assert!(d > -0.1, "bugs {i} and {j} still overlap by {}", -d);
            }
        }
    }

    #[test]
    fn bug_pushes_food_out_of_its_body() {
        let mut env = Environment::new(
            StaticTimePoint::default(),
            vec![FoodCreateInfo {
                position: (4., 1.).into(),
                resource: Resource::Ammonia,
                amount: noneg_float(1.),
                emitter: None,
            }],
            vec![],
            vec![BugCreateInfo {
                chromosome: founder_chromosome(&[]),
                position: (0., 0.).into(),
                rotation: Angle::from_radians(0.),
            }],
        );
        let mut rng = Pcg64::seed_from_u64(0);
        for _ in 0..30 {
            env.proceed(Duration::from_millis(1000 / 30), &mut rng);
        }
        let bug = env.find_bug_by_id(0).unwrap();
        let food = env.food().next().unwrap();
        let s = crate::shape::point_separation(
            &bug.hit_shape(),
            food.position().into(),
            V2::new(1., 0.),
        );
        let d = s.distance(
            bug.hit_shape().radius - bug.collision_margin(),
            food.radius().unwrap(),
        );
        assert!(d > -0.1, "food is still inside the bug by {}", -d);
        // light food is pushed, the heavy bug barely moves
        assert!((V2::from(bug.position())).len() < 1.);
        // it stops eventually
        drop(bug);
        for _ in 0..300 {
            env.proceed(Duration::from_millis(1000 / 30), &mut rng);
        }
        assert!(env.food().all(|f| !f.is_awake()));
    }

    fn food_env(
        food: Vec<(Float, Float, Resource, Float, Option<usize>)>,
    ) -> Environment<StaticTimePoint> {
        Environment::new(
            StaticTimePoint::default(),
            food.into_iter()
                .map(|(x, y, resource, amount, emitter)| FoodCreateInfo {
                    position: (x, y).into(),
                    resource,
                    amount: noneg_float(amount),
                    emitter,
                })
                .collect(),
            vec![],
            vec![],
        )
    }

    #[test]
    fn touching_food_of_the_same_resource_merges() {
        use Resource::*;
        // radius of 1 unit is ~2.8: the first two touch, the third one is far away
        let mut env = food_env(vec![
            (0., 0., Sugar, 1., Some(3)),
            (5., 0., Sugar, 3., Some(4)),
            (100., 0., Sugar, 1., None),
            // a different resource only collides
            (100., 4., Ammonia, 1., None),
        ]);
        let mut rng = Pcg64::seed_from_u64(0);
        env.proceed(Duration::from_millis(1000 / 30), &mut rng);
        let sugar: Vec<_> = env.food().filter(|f| f.resource() == Sugar).collect();
        assert_eq!(sugar.len(), 2);
        let merged = sugar
            .iter()
            .find(|f| f.amount() == noneg_float(4.))
            .unwrap();
        // at the center of mass, emitters differ so it has none
        assert!((*merged.position().x() - 3.75).abs() < 1e-9);
        assert_eq!(merged.emitter(), None);
        assert_eq!(env.food().count(), 3);
        let total: Float = env.food().map(|f| f.amount().unwrap()).sum();
        assert!((total - 6.).abs() < 1e-9);
    }

    #[test]
    fn big_and_small_food_of_different_resources_do_not_overlap() {
        use Resource::*;
        // radius ~17.8 and ~1.3, overlapping by 2
        let mut env = food_env(vec![
            (0., 0., Sugar, 40., None),
            (17., 0., Ammonia, 0.2, None),
        ]);
        let mut rng = Pcg64::seed_from_u64(0);
        for _ in 0..60 {
            env.proceed(Duration::from_millis(1000 / 30), &mut rng);
        }
        let food: Vec<_> = env.food().collect();
        let gap = (V2::from(food[0].position()) - V2::from(food[1].position())).len()
            - food[0].radius().unwrap()
            - food[1].radius().unwrap();
        assert!(
            gap > -2. * physics::SLOP,
            "visual circles overlap by {}",
            -gap
        );
    }

    #[test]
    fn bugs_see_big_food_by_its_edge() {
        let mut chromosome = founder_chromosome(&[]);
        // vision range 200, half arc ~1.93 rad (~110°)
        chromosome.genes[genome::body::VISION_RANGE] = 2.;
        let bug = Bug::give_birth_to_founder(
            &mut 0,
            SpeciesTags::default(),
            chromosome,
            (0., 0.).into(),
            Angle::from_radians(0.),
            StaticTimePoint::default(),
        );
        let range = bug.vision_range().unwrap();
        let sees = |center: (Float, Float), amount: Float| {
            let env = food_env(vec![(
                center.0,
                center.1,
                Resource::Hydrocarbon,
                amount,
                None,
            )]);
            bug.find_nearest_food_in_vision_arc(&env).is_some()
        };
        let radius = |amount| food_radius(noneg_float(amount)).unwrap();
        // the center is out of range, the edge is not
        assert!(sees((range + radius(400.) - 5., 0.), 400.));
        assert!(!sees((range + radius(400.) + 5., 0.), 400.));
        // the center is out of the vision arc (to the side), part of the food is in it
        // (at ~130°)
        assert!(sees((-40., 48.), 400.));
        assert!(!sees((-40., 48.), 1.));
    }

    #[test]
    fn brain_sees_no_gap_to_food_it_touches() {
        let mut env = Environment::new(
            StaticTimePoint::default(),
            vec![FoodCreateInfo {
                position: (13., 0.).into(),
                resource: Resource::Hydrocarbon,
                amount: noneg_float(30.),
                emitter: None,
            }],
            vec![],
            vec![BugCreateInfo {
                chromosome: founder_chromosome(&[]),
                position: (0., 0.).into(),
                rotation: Angle::from_radians(0.),
            }],
        );
        let mut rng = Pcg64::seed_from_u64(0);
        for _ in 0..10 {
            env.proceed(Duration::from_millis(1000 / 30), &mut rng);
        }
        let bug = env.find_bug_by_id(0).unwrap();
        let input = bug.last_brain_log().unwrap().input;
        let gap = input.nearest_food.as_ref().unwrap().gap.unwrap();
        assert!(gap < 0.1, "{gap}");
        assert!(!bug.last_reactor_log().intake.is_empty(), "it eats");
    }

    #[test]
    fn food_attraction_range_is_a_world_rule() {
        use Resource::*;
        let r = food_radius(noneg_float(1.)).unwrap();
        // gap of one radius: too far for the default range of 0.1
        let run = |range: Float| {
            let mut env = food_env(vec![
                (0., 0., Acetate, 1., None),
                (3. * r, 0., Acetate, 1., None),
            ]);
            env.set_rules(Rules {
                food_attraction_range: range,
                ..Default::default()
            });
            let mut rng = Pcg64::seed_from_u64(0);
            for _ in 0..300 {
                env.proceed(Duration::from_millis(1000 / 30), &mut rng);
            }
            env.food().count()
        };
        assert_eq!(run(physics::FOOD_ATTRACTION_RANGE), 2);
        assert_eq!(run(1.5), 1);
        // older saves get the default
        let rules: Rules = serde_json::from_str("{}").unwrap();
        assert_eq!(rules, Rules::default());
        assert_eq!(rules.food_attraction_range, physics::FOOD_ATTRACTION_RANGE);
    }

    #[test]
    fn constant_attraction_pulls_harder_far_away() {
        use Resource::*;
        let r = food_radius(noneg_float(1.)).unwrap();
        // steps until two crumbs a radius apart merge
        let merge_steps = |falloff: AttractionFalloff| {
            let mut env = food_env(vec![
                (0., 0., Acetate, 1., None),
                (3. * r, 0., Acetate, 1., None),
            ]);
            env.set_rules(Rules {
                food_attraction_range: 1.5,
                food_attraction_falloff: falloff,
                ..Default::default()
            });
            let mut rng = Pcg64::seed_from_u64(0);
            (0..600)
                .find(|_| {
                    env.proceed(Duration::from_millis(1000 / 30), &mut rng);
                    env.food().count() == 1
                })
                .expect("they merge")
        };
        let (constant, inverse_square) = (
            merge_steps(AttractionFalloff::Constant),
            merge_steps(AttractionFalloff::InverseSquare),
        );
        assert!(constant < inverse_square, "{constant} vs {inverse_square}");
        assert_eq!("constant".parse(), Ok(AttractionFalloff::Constant));
        assert_eq!(
            AttractionFalloff::InverseSquare.to_string(),
            "inverse-square"
        );
    }

    #[test]
    fn a_crumb_is_drawn_into_a_resting_blob() {
        use Resource::*;
        // radii ~28.2 and ~2.8: the gap of 1 is beyond 0.1 of the smaller radius, within 0.1 of
        // the average one
        let (big, small) = (
            food_radius(noneg_float(100.)).unwrap(),
            food_radius(noneg_float(1.)).unwrap(),
        );
        // the blob just left of a chunk border (x = 0), so only the widened search finds it
        let mut env = food_env(vec![(-0.5, 10., Acetate, 100., None)]);
        let mut rng = Pcg64::seed_from_u64(0);
        for _ in 0..10 {
            env.proceed(Duration::from_millis(1000 / 30), &mut rng);
        }
        assert!(env.food().all(|f| !f.is_awake()), "the blob rests");
        assert_eq!(env.awake_food_count(), 0);
        env.place_food(FoodCreateInfo {
            position: (-0.5 + big + small + 1., 10.).into(),
            resource: Acetate,
            amount: noneg_float(1.),
            emitter: None,
        });
        env.proceed(Duration::from_millis(1000 / 30), &mut rng);
        assert_eq!(
            env.awake_food_count(),
            env.food().filter(|f| f.is_awake()).count()
        );
        assert!(env.awake_food_count() > 0, "the crumb is pulled");
        for _ in 0..300 {
            env.proceed(Duration::from_millis(1000 / 30), &mut rng);
        }
        assert_eq!(env.food().count(), 1);
        assert_eq!(env.food().next().unwrap().amount(), noneg_float(101.));
    }

    #[test]
    fn close_food_attracts_and_merges() {
        use Resource::*;
        // radius ~2.82 each, gap 0.2 < 0.1 * radius
        let r = food_radius(noneg_float(1.)).unwrap();
        let mut env = food_env(vec![
            (0., 0., Acetate, 1., None),
            (2. * r + 0.2, 0., Acetate, 1., None),
        ]);
        let mut rng = Pcg64::seed_from_u64(0);
        for _ in 0..90 {
            env.proceed(Duration::from_millis(1000 / 30), &mut rng);
        }
        assert_eq!(env.food().count(), 1);
        assert_eq!(env.food().next().unwrap().amount(), noneg_float(2.));
    }

    #[test]
    fn founder_reaches_food_beside_it() {
        // food to the side, close: a bug which turns too slowly circles around it
        for (x, y) in [(0., 15.), (5., -12.), (-10., 10.), (0., 30.)] {
            let mut env = Environment::new(
                StaticTimePoint::default(),
                vec![FoodCreateInfo::hydrocarbon((x, y).into(), noneg_float(1.))],
                vec![],
                vec![BugCreateInfo {
                    chromosome: founder_chromosome(&founder_locomotion()),
                    position: (0., 0.).into(),
                    rotation: Angle::from_radians(0.),
                }],
            );
            let mut rng = Pcg64::seed_from_u64(0);
            // 10 seconds
            for _ in 0..300 {
                env.proceed(Duration::from_millis(1000 / 30), &mut rng);
            }
            let left = env.food().map(|f| f.amount().unwrap()).sum::<Float>();
            assert!(left < 0.5, "food at ({x}, {y}): {left} left");
        }
    }

    #[test]
    fn bug_eats_food_touching_its_back() {
        // a narrow vision arc looking forward, the food is right behind
        let mut chromosome = founder_chromosome(&[]);
        chromosome.genes[genome::body::VISION_RANGE] = 3.;
        let mut env = Environment::new(
            StaticTimePoint::default(),
            vec![FoodCreateInfo::hydrocarbon(
                (-13., 0.).into(),
                noneg_float(1.),
            )],
            vec![],
            vec![BugCreateInfo {
                chromosome,
                position: (0., 0.).into(),
                rotation: Angle::from_radians(0.),
            }],
        );
        let mut rng = Pcg64::seed_from_u64(0);
        env.proceed(Duration::from_millis(1000 / 30), &mut rng);
        let bug = env.find_bug_by_id(0).unwrap();
        assert!(bug.find_nearest_food_in_vision_arc(&env).is_none());
        assert!(env.food().next().unwrap().amount() < noneg_float(1.));
    }

    #[test]
    fn drain_makes_target_expel_food() {
        let mut drainer =
            founder_chromosome(&[(genome::brain_l1_bias(brain::output::DRAIN_RATE), -3.)]);
        drainer.genes[genome::body::DRAIN] = 1.;
        let target = founder_chromosome(&[]);
        let mut env = Environment::new(
            StaticTimePoint::default(),
            vec![],
            vec![],
            vec![
                BugCreateInfo {
                    chromosome: drainer,
                    position: (0., 0.).into(),
                    rotation: Angle::from_radians(0.),
                },
                BugCreateInfo {
                    chromosome: target,
                    position: (5., 0.).into(),
                    rotation: Angle::from_radians(PI),
                },
            ],
        );
        let total = |env: &Environment<StaticTimePoint>, id| {
            let bug = env.find_bug_by_id(id).unwrap();
            bug.body().total().unwrap()
                + bug
                    .embryo()
                    .map(|e| e.body().total().unwrap())
                    .unwrap_or(0.)
        };
        let before = total(&env, 1);
        let mut rng = Pcg64::seed_from_u64(0);
        // 3 seconds
        for _ in 0..90 {
            env.proceed(Duration::from_millis(1000 / 30), &mut rng);
        }
        let link = *env.find_bug_by_id(0).unwrap().drain_link().unwrap();
        assert_eq!(link.target_id, 1);
        assert!(link.rate > 0.);
        // ~0.375 per second is drained, basal metabolism alone costs ~0.001 per second
        assert!(
            total(&env, 1) < before - 0.9,
            "{} {}",
            total(&env, 1),
            before
        );
        assert!(
            env.food().any(|f| f.emitter() == Some(1)),
            "drained resources are dropped as food by the target"
        );
    }

    #[test]
    fn corpse_contains_everything() {
        let mut env = Environment::new(
            StaticTimePoint::default(),
            vec![],
            vec![],
            vec![BugCreateInfo {
                chromosome: founder_chromosome(&[]),
                position: (0., 0.).into(),
                rotation: Angle::from_radians(0.),
            }],
        );
        let remains = env.find_bug_by_id(0).unwrap().remains();
        let bug = benchmark_internals::find_bug_by_id(&env, 0).unwrap();
        let mut rng = Pcg64::seed_from_u64(0);
        // let it die of old age
        env.now += Duration::from_secs(60 * 60 * 24 * 2);
        env.proceed(Duration::from_millis(1), &mut rng);
        drop(bug);
        assert_eq!(env.bugs_count(), 0);
        let food: Vec<_> = env.food().collect();
        assert_eq!(
            food.len(),
            remains.iter().filter(|(_, a)| *a > noneg_float(0.)).count(),
            "one item per resource"
        );
        assert!(food.iter().all(|f| f.emitter().is_none()));
        let dropped: ResourceMap = food.iter().map(|f| (f.resource(), f.amount())).collect();
        assert_eq!(dropped, remains);
        assert!(
            remains[Resource::Protein] >= noneg_float(10.),
            "growth is expelled as protein"
        );
    }

    #[test]
    fn species_population_matches_living_bugs() {
        let mut env =
            env_presets::less_food_further_from_center(StaticTimePoint::default(), [7; 32]);
        env.add_bug((10., 10.).into());
        env.add_bug((-10., 10.).into());
        for method in [Method::Incremental, Method::Clustering] {
            assert_eq!(env.speciation().registry(method).len(), 3);
        }

        // ~11.1 simulated minutes: both methods split by then (at ~10.1 minutes, ~10% margin),
        // while the population (and so the cost of a step) is still far below its peak.
        for i in 0..20_000 {
            env.proceed(Duration::from_millis(1000 / 30));
            if i % 500 == 0 {
                assert_species_in_sync(&env);
            }
            if env.bugs_count() == 0 {
                break;
            }
        }
        assert_species_in_sync(&env);
        assert!(env.bugs_count() > 0);

        for method in [Method::Incremental, Method::Clustering] {
            for species in env.speciation().registry(method).iter() {
                let c = env.corresponding_species(method, species.id());
                let other = env.speciation().registry(method.other());
                match c.map(|c| c.basis) {
                    Some(CorrespondenceBasis::LivingMembers { shared, total }) => {
                        assert!(!species.is_extinct());
                        assert_eq!(total, species.population());
                        assert!(shared > 0 && shared <= total);
                    }
                    Some(CorrespondenceBasis::Founder) => assert!(species.is_extinct()),
                    None => panic!("{method:?} #{} has no correspondence", species.id()),
                }
                // A living species always maps to a living species.
                if !species.is_extinct() {
                    assert!(!other.get(c.unwrap().species).unwrap().is_extinct());
                }
            }
        }
        for method in [Method::Incremental, Method::Clustering] {
            assert!(
                env.speciation().registry(method).ever_existed() > 3,
                "{method:?} never split"
            );
        }
    }
}

#[cfg(test)]
mod calibration {
    use super::*;
    use crate::{env_presets, time_point::StaticTimePoint};
    use rand::SeedableRng;

    fn quantiles(mut v: Vec<Float>) -> String {
        v.sort_by(|a, b| a.total_cmp(b));
        [0.1, 0.25, 0.5, 0.75, 0.9, 0.99]
            .iter()
            .map(|q| format!("q{}={:.4}", q, v[((v.len() - 1) as Float * q) as usize]))
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// Bugs per body shape and per proportions (half width / half length).
    fn body_plans<T>(env: &Environment<T>) -> String {
        use crate::shape::BodyShape;
        let mut shapes = [0; BodyShape::COUNT];
        // very slender (< 1/4), slender (< 0.6), even (< 1/0.6), wide (< 4), very wide
        let mut aspects = [0; 5];
        for bug in env.bugs() {
            shapes[bug.body_shape().index()] += 1;
            let a = bug.aspect();
            aspects[[0.25, 0.6, 1. / 0.6, 4.]
                .iter()
                .filter(|x| a >= **x)
                .count()] += 1;
        }
        let shapes = BodyShape::ALL
            .iter()
            .map(|s| format!("{}={}", s.name(), shapes[s.index()]))
            .collect::<Vec<_>>()
            .join(" ");
        format!(
            "{shapes} | very_slender={} slender={} even={} wide={} very_wide={}",
            aspects[0], aspects[1], aspects[2], aspects[3], aspects[4]
        )
    }

    /// Competition of body plans: the default world with 25 founder lineages of every shape
    /// and proportions (8 times longer than wide to 8 times wider). Prints which survive.
    /// `SEEDS=7,42 MINUTES=60 [KLEIBER=1] cargo test --release -p bugs-lib body_plan_competition -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn body_plan_competition() {
        use crate::shape::BodyShape;
        let seeds: Vec<u8> = std::env::var("SEEDS")
            .unwrap_or("7".into())
            .split(',')
            .map(|x| x.parse().unwrap())
            .collect();
        let minutes: u64 = std::env::var("MINUTES")
            .unwrap_or("60".into())
            .parse()
            .unwrap();
        for seed in seeds {
            let mut env =
                env_presets::less_food_further_from_center(StaticTimePoint::default(), [seed; 32])
                    .with_rules(rules_from_env());
            let mut rng = Pcg64::seed_from_u64(seed as u64);
            for (i, shape) in BodyShape::ALL.iter().enumerate() {
                for (j, aspect_gene) in [-3., -1.5, 0., 1.5, 3.].iter().enumerate() {
                    let mut chromosome = founder_chromosome(&founder_locomotion());
                    let genes = &mut chromosome.genes;
                    genes[genome::body::SHAPE].fill(0.);
                    genes[genome::body::SHAPE.start + shape.index()] = 1.;
                    genes[genome::body::ASPECT] = *aspect_gene;
                    let now = env.now().clone();
                    let bug = Bug::give_birth_to_founder(
                        &mut env.env.next_bug_id,
                        SpeciesTags::default(),
                        chromosome,
                        ((i as Float - 2.) * 60., (j as Float - 2.) * 60.).into(),
                        Angle::from_radians(rng.random_range(0. ..(PI * 2.))),
                        now,
                    );
                    env.env.add_founder(bug);
                }
            }
            for minute in 0..=minutes {
                while env.now().duration_since(env.creation_time())
                    < Duration::from_secs(minute * 60)
                {
                    env.proceed(Duration::from_millis(1000 / 30));
                }
                if minute % 5 == 0 {
                    println!(
                        "seed {seed} {minute:>3}m bugs={:>4} {}",
                        env.bugs_count(),
                        body_plans(&env)
                    );
                }
                if env.bugs_count() == 0 {
                    break;
                }
            }
        }
    }

    /// Rules of calibration runs: `KLEIBER=1` enables Kleiber's law, `FOOD_ATTRACTION_RANGE=x`
    /// sets the attraction range of food, `FOOD_ATTRACTION_FALLOFF=constant` its falloff.
    fn rules_from_env() -> Rules {
        Rules {
            kleiber: std::env::var("KLEIBER").is_ok_and(|v| v == "1"),
            food_attraction_range: std::env::var("FOOD_ATTRACTION_RANGE")
                .map(|v| v.parse().unwrap())
                .unwrap_or(physics::FOOD_ATTRACTION_RANGE),
            food_attraction_falloff: std::env::var("FOOD_ATTRACTION_FALLOFF")
                .map(|v| v.parse().unwrap())
                .unwrap_or_default(),
        }
    }

    /// Helps tuning physiology constants and founder genes: prints population and metabolism
    /// statistics once per simulated minute.
    /// `SEEDS=7,42 MINUTES=20 [KLEIBER=1] cargo test --release -p bugs-lib print_population -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn print_population() {
        use crate::resources::{Resource, RECIPES};
        let seeds: Vec<u8> = std::env::var("SEEDS")
            .unwrap_or("7".into())
            .split(',')
            .map(|x| x.parse().unwrap())
            .collect();
        let minutes: u64 = std::env::var("MINUTES")
            .unwrap_or("20".into())
            .parse()
            .unwrap();
        for seed in seeds {
            let mut env =
                env_presets::less_food_further_from_center(StaticTimePoint::default(), [seed; 32])
                    .with_rules(rules_from_env());
            env.add_bug((10., 10.).into());
            env.add_bug((-10., 10.).into());
            for minute in 1..=minutes {
                while env.now().duration_since(env.creation_time())
                    < Duration::from_secs(minute * 60)
                {
                    env.proceed(Duration::from_millis(1000 / 30));
                }
                let n = env.bugs_count().max(1) as Float;
                let mut resources = ResourceMap::default();
                let mut size = 0.;
                let mut embryos = 0;
                let mut recipes = [0.; crate::resources::RECIPE_COUNT];
                let (mut heat, mut starvation, mut intake, mut drainers) = (0., 0., 0., 0);
                let mut enzymes = [0.; crate::resources::RECIPE_COUNT];
                let mut consumption = [0.; Resource::COUNT];
                let mut upkeep = 0.;
                for bug in env.bugs() {
                    resources.add_map(bug.resources());
                    size += bug.size().unwrap();
                    embryos += bug.embryo().is_some() as usize;
                    let log = bug.last_reactor_log();
                    for (i, u) in log.recipe_units.iter().enumerate() {
                        recipes[i] += u;
                    }
                    heat += log.heat;
                    starvation += log.starvation;
                    intake += log.intake.total().unwrap();
                    drainers += bug.drain_link().is_some() as usize;
                    for (i, e) in enzymes.iter_mut().enumerate() {
                        *e += bug.enzyme_level(i).unwrap();
                    }
                    for r in Resource::ALL {
                        consumption[r.index()] += bug.consumption_rate(r).unwrap();
                    }
                    upkeep += log.upkeep;
                }
                let mut food = ResourceMap::default();
                for f in env.food() {
                    food.add(f.resource(), f.amount());
                }
                let fmt = |m: &ResourceMap, k: Float| {
                    m.iter()
                        .map(|(r, a)| format!("{}={:.3}", r.name(), a.unwrap() / k))
                        .collect::<Vec<_>>()
                        .join(" ")
                };
                println!(
                    "seed {seed} {minute:>3}m bugs={} food={} size={:.3} embryos={} drainers={} species={}/{}",
                    env.bugs_count(),
                    env.food_count(),
                    size / n,
                    embryos,
                    drainers,
                    env.speciation().registry(crate::species::Method::Incremental).alive().count(),
                    env.speciation().registry(crate::species::Method::Clustering).alive().count(),
                );
                println!("    avg bug: {}", fmt(&resources, n));
                println!(
                    "    avg/s: intake={:.4} heat={:.4} starvation={:.5} {}",
                    intake / n,
                    heat / n,
                    starvation / n,
                    RECIPES
                        .iter()
                        .zip(recipes)
                        .map(|(r, u)| format!("{}={:.4}", r.name, u / n))
                        .collect::<Vec<_>>()
                        .join(" ")
                );
                println!("    food total: {}", fmt(&food, 1.));
                println!(
                    "    avg genes: upkeep={:.5}/s enzymes: {} consumption: {}",
                    upkeep / n,
                    RECIPES
                        .iter()
                        .zip(enzymes)
                        .map(|(r, e)| format!("{}={:.2}", r.name, e / n))
                        .collect::<Vec<_>>()
                        .join(" "),
                    Resource::ALL
                        .iter()
                        .map(|r| format!("{}={:.2}", r.name(), consumption[r.index()] / n))
                        .collect::<Vec<_>>()
                        .join(" ")
                );
                println!("    body plans: {}", body_plans(&env));
                let _ = Resource::ALL;
                if env.bugs_count() == 0 {
                    break;
                }
            }
        }
    }

    /// Helps choosing speciation thresholds: prints distributions of parent-to-child and pairwise
    /// signature distances and the resulting species counts.
    /// `cargo test --release -p bugs-lib print_distance_distributions -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn print_distance_distributions() {
        let mut rng = Pcg64::seed_from_u64(1);
        for seed in [7u8, 42] {
            let mut env =
                env_presets::less_food_further_from_center(StaticTimePoint::default(), [seed; 32]);
            for minutes in [10, 30, 90] {
                while env.now().duration_since(env.creation_time())
                    < Duration::from_secs(minutes * 60)
                {
                    env.proceed(Duration::from_millis(1000 / 30));
                }
                let bugs: Vec<_> = env
                    .bugs()
                    .map(|b| (b.chromosome().clone(), b.signature().clone()))
                    .collect();
                let mutation: Vec<Float> = bugs
                    .iter()
                    .flat_map(|(c, s)| {
                        (0..5)
                            .map(|_| {
                                let m = c.clone().mutated(|_, _| 0.01..0.8, 0.01, &mut rng);
                                crate::bug::signature_of_chromosome(&m).distance(s)
                            })
                            .collect::<Vec<_>>()
                    })
                    .collect();
                let step = (bugs.len() / 300).max(1);
                let sample: Vec<_> = bugs.iter().step_by(step).collect();
                let mut pairs = vec![];
                for a in 0..sample.len() {
                    for b in a + 1..sample.len() {
                        pairs.push(sample[a].1.distance(&sample[b].1));
                    }
                }
                let zero = mutation.iter().filter(|d| **d == 0.).count() as Float
                    / mutation.len() as Float;
                println!("seed {seed} t={minutes}m bugs={}", bugs.len());
                println!(
                    "  parent->child (zero {:.0}%): {}",
                    zero * 100.,
                    quantiles(mutation)
                );
                println!("  pairwise:                 {}", quantiles(pairs));
                for method in [
                    crate::species::Method::Incremental,
                    crate::species::Method::Clustering,
                ] {
                    let r = env.speciation().registry(method);
                    let alive: Vec<_> = r.alive().map(|s| s.population()).collect();
                    let big = r.iter().filter(|s| s.peak_population() >= 5).count();
                    println!(
                        "  {method:?}: ever={} remembered={} peak>=5: {} alive={} pops={:?}",
                        r.ever_existed(),
                        r.len(),
                        big,
                        alive.len(),
                        &alive[..alive.len().min(12)]
                    );
                }
            }
        }
    }
}
