use crate::utils::float_consts::PI;
use crate::{
    color::Color,
    math::{self, clamp_into_range, noneg_float, Angle, DeltaAngle, NoNeg},
    resources::{ResourceMap, RECIPE_COUNT},
    shape::{BodyShape, Decoration},
    utils::{Float, RequiredToBeInRange as _},
};
use simple_neural_net::{Arr, Layer as _, Perceptron, PerceptronLayer};

pub const INPUT_SIZE: usize = 29;
pub const HIDDEN_SIZE: usize = 16;
pub const OUTPUT_SIZE: usize = 16;

simple_neural_net::compose_layers!(Net, INPUT_SIZE, HIDDEN_SIZE, OUTPUT_SIZE);

/// Number of genes encoding a brain. Layout (relative to the start of the brain region):
/// first layer weights (neuron-major), second layer weights (neuron-major),
/// first layer biases, second layer biases.
/// A neuron computes `normalizer(sum(weight * input) - bias)`, so a bias works as a threshold.
pub const GENES_LEN: usize =
    INPUT_SIZE * HIDDEN_SIZE + HIDDEN_SIZE * OUTPUT_SIZE + HIDDEN_SIZE + OUTPUT_SIZE;

pub(crate) const L0_WEIGHTS_START: usize = 0;
pub(crate) const L1_WEIGHTS_START: usize = L0_WEIGHTS_START + INPUT_SIZE * HIDDEN_SIZE;
pub(crate) const L0_BIASES_START: usize = L1_WEIGHTS_START + HIDDEN_SIZE * OUTPUT_SIZE;
pub(crate) const L1_BIASES_START: usize = L0_BIASES_START + HIDDEN_SIZE;

/// Gene index (relative to the brain region) of the weight connecting `input` to hidden `neuron`.
pub(crate) const fn l0_weight_gene(neuron: usize, input: usize) -> usize {
    L0_WEIGHTS_START + neuron * INPUT_SIZE + input
}

/// Gene index (relative to the brain region) of the weight connecting hidden `neuron` to `output`.
pub(crate) const fn l1_weight_gene(output: usize, neuron: usize) -> usize {
    L1_WEIGHTS_START + output * HIDDEN_SIZE + neuron
}

pub(crate) const fn l0_bias_gene(neuron: usize) -> usize {
    L0_BIASES_START + neuron
}

pub(crate) const fn l1_bias_gene(output: usize) -> usize {
    L1_BIASES_START + output
}

/// Indices of net inputs.
pub mod input {
    use crate::{
        resources::Resource,
        shape::{BodyShape, Decoration},
    };

    /// Total amount of resources relative to capacity.
    pub const TOTAL_FILL: usize = 0;
    pub const FOOD_DISTANCE: usize = 1;
    pub const FOOD_DIRECTION: usize = 2;
    pub const FOOD_RADIUS: usize = 3;
    pub const AGE: usize = 4;
    pub const BUG_DISTANCE: usize = 5;
    pub const BUG_DIRECTION: usize = 6;
    pub const BUG_COLOR_A: usize = 7;
    pub const BUG_COLOR_R: usize = 8;
    pub const BUG_COLOR_G: usize = 9;
    pub const BUG_COLOR_B: usize = 10;
    pub const BUG_RADIUS: usize = 11;
    /// Embryo growth relative to the growth at which birth happens.
    pub const EMBRYO_FILL: usize = 12;
    const RESOURCE_FILL_START: usize = 13;
    /// Growth relative to max growth.
    pub const GROWTH_FILL: usize = RESOURCE_FILL_START + Resource::COUNT;
    /// Consumption gene of the resource of the nearest food (clamped to 1).
    pub const FOOD_APPETITE: usize = GROWTH_FILL + 1;
    /// 1 if somebody drained this bug during the previous step.
    pub const BEING_DRAINED: usize = FOOD_APPETITE + 1;
    /// Shape of the nearest bug, one hot: one input per shape except the capsule (all zeros).
    const BUG_SHAPE_START: usize = BEING_DRAINED + 1;
    /// Decoration of the nearest bug, one hot: one input per decoration except none (all zeros).
    const BUG_DECORATION_START: usize = BUG_SHAPE_START + BodyShape::COUNT - 1;

    /// Input which is 1 when the nearest bug has `shape` (`None` for the capsule).
    pub const fn bug_shape(shape: BodyShape) -> Option<usize> {
        match shape.index() {
            0 => None,
            i => Some(BUG_SHAPE_START + i - 1),
        }
    }

    /// Input which is 1 when the nearest bug has `decoration` (`None` for no decoration).
    pub const fn bug_decoration(decoration: Decoration) -> Option<usize> {
        match decoration.index() {
            0 => None,
            i => Some(BUG_DECORATION_START + i - 1),
        }
    }

    /// Amount of `resource` relative to capacity.
    pub const fn resource_fill(resource: Resource) -> usize {
        RESOURCE_FILL_START + resource.index()
    }

    /// Short labels for the brain view.
    pub const LABELS: [&str; super::INPUT_SIZE] = [
        "Fil", "FP/", "R-F", "FS", "A", "BP/", "R-B", "a", "r", "g", "b", "BS", "Emb", "Hc", "Su",
        "ATP", "Pr", "Ac", "Am", "Gr", "Ap", "Drd", "Pc", "Rr", "Hx", "Dm", "Ha", "Te", "Fl",
    ];

    /// Full names for the brain view, in the same order as [`LABELS`].
    pub const NAMES: [&str; super::INPUT_SIZE] = [
        "total fill: all resources / capacity",
        "gap to nearest edible food: sqrt(gap between collision surfaces / vision range)",
        "direction to nearest edible food (relative to rotation)",
        "radius of nearest edible food relative to eat range",
        "age / max age",
        "gap to nearest bug: sqrt(gap between collision surfaces / vision range)",
        "direction to nearest bug (relative to rotation)",
        "color of nearest bug: alpha",
        "color of nearest bug: red",
        "color of nearest bug: green",
        "color of nearest bug: blue",
        "eat range of nearest bug relative to own",
        "embryo fill: embryo growth / birth target",
        "hydrocarbon / capacity",
        "sugar / capacity",
        "ATP / capacity",
        "protein / capacity",
        "acetate / capacity",
        "ammonia / capacity",
        "growth fill: growth / max growth",
        "appetite: consumption rate of the nearest food's resource",
        "being drained (1 if drained during previous step)",
        "nearest bug shape: pointy capsule",
        "nearest bug shape: rounded rectangle",
        "nearest bug shape: hexagon",
        "nearest bug shape: diamond",
        "nearest bug decoration: hairs",
        "nearest bug decoration: tentacles",
        "nearest bug decoration: flagellum",
    ];
}

/// Indices of net outputs.
pub mod output {
    use crate::resources::{RecipeId, RECIPE_COUNT};

    pub const VELOCITY: usize = 0;
    pub const DESIRED_ROTATION: usize = 1;
    pub const ROTATION_VELOCITY: usize = 2;
    pub const BABY_CHARGING_RATE: usize = 3;
    const RECIPE_RATE_START: usize = 4;
    pub const GROWTH_RATE: usize = RECIPE_RATE_START + RECIPE_COUNT;
    pub const DRAIN_RATE: usize = GROWTH_RATE + 1;
    /// How eagerly waste is expelled: scales waste thresholds by `1 - x`.
    pub const EXPEL_RATE: usize = DRAIN_RATE + 1;
    /// Outputs that affect behaviour. The rest are not connected to anything.
    pub const USED: usize = EXPEL_RATE + 1;

    /// Rate of `recipe` relative to its enzyme level.
    pub const fn recipe_rate(recipe: RecipeId) -> usize {
        RECIPE_RATE_START + recipe
    }

    /// Outputs read as non negative rates with `max(0, x)`.
    /// Negative activation means "off", which lets a single neuron switch a process.
    pub const fn is_rectified(output: usize) -> bool {
        output >= RECIPE_RATE_START && output < USED
    }

    /// Short labels for the brain view.
    pub const LABELS: [&str; super::OUTPUT_SIZE] = [
        "V", "R", "RV", "BR", "Dg", "Fe", "Ox", "PS", "Ca", "AA", "GI", "Drn", "Exp", "-", "-", "-",
    ];

    /// Full names for the brain view, in the same order as [`LABELS`].
    pub const NAMES: [&str; super::OUTPUT_SIZE] = [
        "velocity",
        "desired rotation (relative to current)",
        "rotation velocity",
        "embryo charging rate (negative reabsorbs the embryo)",
        "digestion rate",
        "fermentation rate",
        "acetate oxidation rate",
        "protein synthesis rate",
        "catabolism rate",
        "ammonia assimilation rate",
        "growth investment rate",
        "drain rate",
        "expel rate (scales waste thresholds)",
        "unused",
        "unused",
        "unused",
    ];
}

/// Activations of all layers: input, hidden, output.
pub type Activations = (
    [Float; INPUT_SIZE],
    [Float; HIDDEN_SIZE],
    [Float; OUTPUT_SIZE],
);

fn angle_to_activation(a: Angle<Float>) -> Float {
    math::fit_into_range(a.radians(), 0. ..PI * 2., -1. ..1.).unwrap()
}

fn activation_to_angle(a: Float) -> Angle<Float> {
    Angle::from_radians(math::fit_into_range_inclusive(a, -1. ..=1., 0. ..=PI * 2.).unwrap())
}

fn delta_angle_to_activation(a: DeltaAngle<Float>) -> Float {
    math::fit_into_range(a.radians(), (-PI * 2.)..PI * 2., -1. ..1.).unwrap()
}

fn activation_to_delta_angle(a: Float) -> DeltaAngle<Float> {
    DeltaAngle::from_radians(
        math::fit_into_range_inclusive(a, -1. ..=1., (-PI * 2.)..=PI * 2.).unwrap(),
    )
}

fn activation_to_noneg_delta_angle(a: Float) -> DeltaAngle<NoNeg<Float>> {
    DeltaAngle::from_radians(
        NoNeg::wrap(math::fit_into_range_inclusive(a.abs(), 0. ..=1., 0. ..=PI * 2.).unwrap())
            .unwrap(),
    )
}

fn relative_radius_to_activation(relative_radius: NoNeg<Float>) -> Float {
    clamp_into_range(
        relative_radius.unwrap(),
        MIN_RELATIVE_RADIUS.unwrap()..=MAX_RELATIVE_RADIUS.unwrap(),
        0. ..=1.,
    )
}

/// `sqrt(gap / vision range)` clamped into `0..=1`: 0 when touching, with fine resolution close
/// to contact.
fn gap_to_activation(gap: NoNeg<Float>, vision_range: NoNeg<Float>) -> Float {
    if vision_range == noneg_float(0.) {
        1.
    } else {
        (gap / vision_range).unwrap().min(1.).sqrt()
    }
}

/// `part / whole` clamped into `0..=1` (0 if `whole` is 0).
fn fraction(part: NoNeg<Float>, whole: NoNeg<Float>) -> Float {
    if whole == noneg_float(0.) {
        0.
    } else {
        (part / whole).unwrap().min(1.)
    }
}

/// Activation function: like a sigmoid from -1 to 1, without an exponent.
#[inline(always)]
fn fast_fake_sigmoid(x: Float) -> Float {
    x / (1. + x.abs())
}

fn rectify(activation: Float) -> NoNeg<Float> {
    NoNeg::wrap(activation.max(0.)).unwrap()
}

const MAX_RELATIVE_RADIUS: NoNeg<Float> = noneg_float(64.);
const MIN_RELATIVE_RADIUS: NoNeg<Float> = noneg_float(0.);

#[derive(Clone)]
pub struct Brain {
    net: Net<Float>,
}

#[derive(Debug, Clone)]
pub struct FoodInfo {
    /// Gap between the collision surfaces of the bug and the food (0 when touching).
    pub gap: NoNeg<Float>,
    pub direction: Angle<Float>,
    pub relative_radius: NoNeg<Float>,
    /// Consumption gene of the food's resource.
    pub appetite: NoNeg<Float>,
}

#[derive(Debug, Clone)]
pub struct BugInfo {
    /// Gap between the collision surfaces of the two bugs (0 when touching).
    pub gap: NoNeg<Float>,
    pub direction: Angle<Float>,
    pub color: Color,
    pub relative_radius: NoNeg<Float>,
    pub shape: BodyShape,
    pub decoration: Decoration,
}

#[derive(Debug, Clone)]
pub struct Input {
    pub resources: ResourceMap,
    pub capacity: NoNeg<Float>,
    pub growth: NoNeg<Float>,
    pub max_growth: NoNeg<Float>,
    pub embryo_growth: NoNeg<Float>,
    pub embryo_growth_target: NoNeg<Float>,
    pub being_drained: bool,
    pub rotation: Angle<Float>,
    pub age: NoNeg<Float>,
    pub vision_range: NoNeg<Float>,
    pub nearest_food: Option<FoodInfo>,
    pub nearest_bug: Option<BugInfo>,
}

#[derive(Debug, Clone)]
pub struct Output {
    /// in pixels per second
    pub velocity: Float,
    /// rotaion relative to self rotation
    pub relative_desired_rotation: DeltaAngle<Float>,
    /// per second
    pub rotation_velocity: DeltaAngle<NoNeg<Float>>,
    /// Embryo charging rate relative to the max (-1..=1).
    /// Negative means reabsorbing the embryo back into the parent.
    pub baby_charging_rate: Float,
    /// Rate of each recipe relative to its enzyme level (0..=1)
    pub recipe_rates: [NoNeg<Float>; RECIPE_COUNT],
    /// Growth investment rate relative to the max (0..=1)
    pub growth_rate: NoNeg<Float>,
    /// Drain rate relative to the drain strength (0..=1)
    pub drain_rate: NoNeg<Float>,
    /// How eagerly waste is expelled (0..=1): 0 - at waste thresholds set by genes,
    /// 1 - everything that genes mark as waste.
    pub expel_rate: NoNeg<Float>,
}

pub(crate) struct VerboseOutput {
    pub output: Output,
    pub activations: Activations,
}

impl From<&Input> for [Float; INPUT_SIZE] {
    fn from(value: &Input) -> Self {
        let mut r = [0.; INPUT_SIZE];
        r[input::TOTAL_FILL] = fraction(value.resources.total(), value.capacity);
        for (resource, amount) in value.resources.iter() {
            r[input::resource_fill(resource)] = fraction(amount, value.capacity);
        }
        r[input::GROWTH_FILL] = fraction(value.growth, value.max_growth);
        r[input::EMBRYO_FILL] = fraction(value.embryo_growth, value.embryo_growth_target);
        r[input::BEING_DRAINED] = if value.being_drained { 1. } else { 0. };
        r[input::FOOD_DISTANCE] = value
            .nearest_food
            .as_ref()
            .map(|x| gap_to_activation(x.gap, value.vision_range))
            .unwrap_or(1.);
        r[input::FOOD_DIRECTION] = value
            .nearest_food
            .as_ref()
            .map(|d| delta_angle_to_activation(d.direction.signed_distance(value.rotation)))
            .unwrap_or(0.);
        r[input::FOOD_RADIUS] = value
            .nearest_food
            .as_ref()
            .map(|x| relative_radius_to_activation(x.relative_radius))
            .unwrap_or(1.);
        r[input::FOOD_APPETITE] = value
            .nearest_food
            .as_ref()
            .map(|x| x.appetite.unwrap().min(1.))
            .unwrap_or(0.);
        r[input::AGE] = value.age.unwrap();
        r[input::BUG_DISTANCE] = value
            .nearest_bug
            .as_ref()
            .map(|p| gap_to_activation(p.gap, value.vision_range))
            .unwrap_or(1.);
        r[input::BUG_DIRECTION] = value
            .nearest_bug
            .as_ref()
            .map(|d| delta_angle_to_activation(d.direction.signed_distance(value.rotation)))
            .unwrap_or(0.);
        if let Some(bug) = &value.nearest_bug {
            r[input::BUG_COLOR_A] = bug.color.a;
            r[input::BUG_COLOR_R] = bug.color.r;
            r[input::BUG_COLOR_G] = bug.color.g;
            r[input::BUG_COLOR_B] = bug.color.b;
            if let Some(i) = input::bug_shape(bug.shape) {
                r[i] = 1.;
            }
            if let Some(i) = input::bug_decoration(bug.decoration) {
                r[i] = 1.;
            }
        }
        r[input::BUG_RADIUS] = value
            .nearest_bug
            .as_ref()
            .map(|x| relative_radius_to_activation(x.relative_radius))
            .unwrap_or(1.);
        r.required_to_be_in_range(-1. ..=1.).unwrap()
    }
}

impl From<Arr<Float, OUTPUT_SIZE>> for Output {
    fn from(value: Arr<Float, OUTPUT_SIZE>) -> Self {
        Self {
            velocity: value[output::VELOCITY] * 10.,
            relative_desired_rotation: activation_to_delta_angle(value[output::DESIRED_ROTATION]),
            rotation_velocity: activation_to_noneg_delta_angle(value[output::ROTATION_VELOCITY]),
            baby_charging_rate: value[output::BABY_CHARGING_RATE],
            recipe_rates: std::array::from_fn(|i| rectify(value[output::recipe_rate(i)])),
            growth_rate: rectify(value[output::GROWTH_RATE]),
            drain_rate: rectify(value[output::DRAIN_RATE]),
            expel_rate: NoNeg::wrap(value[output::EXPEL_RATE].clamp(0., 1.)).unwrap(),
        }
    }
}

impl Brain {
    pub fn layers(
        &self,
    ) -> (
        &PerceptronLayer<Float, INPUT_SIZE, HIDDEN_SIZE>,
        &PerceptronLayer<Float, HIDDEN_SIZE, OUTPUT_SIZE>,
    ) {
        (&self.net.l0, &self.net.l1)
    }

    /// `genes` is the brain region of a chromosome (see [`GENES_LEN`] for its layout).
    pub(crate) fn new(genes: &[Float]) -> Self {
        assert_eq!(genes.len(), GENES_LEN);

        let l0: [Perceptron<Float, INPUT_SIZE>; HIDDEN_SIZE] = std::array::from_fn(|n| {
            let start = l0_weight_gene(n, 0);
            (
                genes[start..start + INPUT_SIZE].try_into().unwrap(),
                genes[l0_bias_gene(n)],
            )
                .into()
        });
        let l1: [Perceptron<Float, HIDDEN_SIZE>; OUTPUT_SIZE] = std::array::from_fn(|o| {
            let start = l1_weight_gene(o, 0);
            (
                genes[start..start + HIDDEN_SIZE].try_into().unwrap(),
                genes[l1_bias_gene(o)],
            )
                .into()
        });

        Brain {
            net: Net::new(l0.into(), l1.into()),
        }
    }

    pub(crate) fn proceed(&self, input: &Input) -> Output {
        self.net.proceed(&input.into(), fast_fake_sigmoid).into()
    }

    /// Raw output activations for an already encoded input vector.
    pub(crate) fn proceed_raw(&self, input: &[Float; INPUT_SIZE]) -> [Float; OUTPUT_SIZE] {
        let out = self.net.proceed(input, fast_fake_sigmoid);
        std::array::from_fn(|i| out[i])
    }

    pub(crate) fn proceed_verbosely(&self, input: &Input) -> VerboseOutput {
        let i = input.into();
        let (r0, r1) = self.net.proceed_verbosely(&i, fast_fake_sigmoid);
        VerboseOutput {
            output: r1.clone().into(),
            activations: (i, *r0, *r1),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::resources::{Resource, RECIPES};

    /// The net computes the same as the gene layout read directly.
    #[test]
    fn forward_pass_matches_genes() {
        let genes: Vec<Float> = (0..GENES_LEN)
            .map(|k| ((k * 7919 % 1000) as Float / 500. - 1.) * 0.5)
            .collect();
        let input: [Float; INPUT_SIZE] =
            std::array::from_fn(|i| ((i * 37 % 29) as Float / 14. - 1.).clamp(-1., 1.));
        let hidden: Vec<Float> = (0..HIDDEN_SIZE)
            .map(|n| {
                let sum: Float = (0..INPUT_SIZE)
                    .map(|i| input[i] * genes[l0_weight_gene(n, i)])
                    .sum();
                fast_fake_sigmoid(sum - genes[l0_bias_gene(n)])
            })
            .collect();
        let expected: Vec<Float> = (0..OUTPUT_SIZE)
            .map(|o| {
                let sum: Float = (0..HIDDEN_SIZE)
                    .map(|n| hidden[n] * genes[l1_weight_gene(o, n)])
                    .sum();
                fast_fake_sigmoid(sum - genes[l1_bias_gene(o)])
            })
            .collect();
        let output = Brain::new(&genes).proceed_raw(&input);
        for o in 0..OUTPUT_SIZE {
            assert!((output[o] - expected[o]).abs() < 1e-5, "{o}");
        }
    }

    #[test]
    fn full_names_match_slots() {
        for r in Resource::ALL {
            assert!(input::NAMES[input::resource_fill(r)].starts_with(r.name()));
        }
        for (i, recipe) in RECIPES.iter().enumerate() {
            assert!(output::NAMES[output::recipe_rate(i)].starts_with(recipe.name));
        }
        assert!(input::NAMES[input::GROWTH_FILL].starts_with("growth"));
        assert!(input::NAMES[input::BEING_DRAINED].starts_with("being drained"));
        assert_eq!(input::bug_shape(BodyShape::Capsule), None);
        for shape in &BodyShape::ALL[1..] {
            assert!(input::NAMES[input::bug_shape(*shape).unwrap()].ends_with(shape.name()));
        }
        assert_eq!(input::bug_decoration(Decoration::None), None);
        for decoration in &Decoration::ALL[1..] {
            let i = input::bug_decoration(*decoration).unwrap();
            assert!(input::NAMES[i].ends_with(decoration.name()));
        }
        assert_eq!(
            input::bug_decoration(Decoration::Flagellum),
            Some(INPUT_SIZE - 1),
            "every input is used"
        );
        assert!(output::NAMES[output::EXPEL_RATE].starts_with("expel"));
        assert!(output::NAMES[output::USED..].iter().all(|n| *n == "unused"));
    }
}
