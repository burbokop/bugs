use crate::{
    color::Color,
    math::{self, clamp_into_range, noneg_float, Angle, DeltaAngle, NoNeg},
    utils::{Float, RequiredToBeInRange as _},
};
use simple_neural_net::{normalizers, Arr, Layer as _, Perceptron, PerceptronLayer};
use std::f64::consts::PI;

// Must match `INPUT_SIZE`, `HIDDEN_SIZE` and `OUTPUT_SIZE` (the macro needs literals).
simple_neural_net::compose_layers!(Net, 24, 16, 16);

pub const INPUT_SIZE: usize = 24;
pub const HIDDEN_SIZE: usize = 16;
pub const OUTPUT_SIZE: usize = 16;

/// Number of genes encoding a brain. Layout (relative to the start of the brain region):
/// first layer weights (neuron-major), second layer weights (neuron-major),
/// first layer biases, second layer biases.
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
    pub const ENERGY: usize = 0;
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
    pub const BABY_CHARGE: usize = 12;

    /// Short labels for the brain view.
    pub const LABELS: [&str; super::INPUT_SIZE] = [
        "E/C", "FP/", "R-F", "FS", "A", "BP/", "R-B", "a", "r", "g", "b", "BS", "B/C", "-", "-",
        "-", "-", "-", "-", "-", "-", "-", "-", "-",
    ];
}

/// Indices of net outputs.
pub mod output {
    pub const VELOCITY: usize = 0;
    pub const DESIRED_ROTATION: usize = 1;
    pub const ROTATION_VELOCITY: usize = 2;
    pub const BABY_CHARGING_RATE: usize = 3;
    /// Outputs that currently affect behaviour.
    pub const USED: usize = 4;

    /// Short labels for the brain view.
    pub const LABELS: [&str; super::OUTPUT_SIZE] = [
        "V", "R", "RV", "BR", "-", "-", "-", "-", "-", "-", "-", "-", "-", "-", "-", "-",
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

const MAX_RELATIVE_RADIUS: NoNeg<Float> = noneg_float(64.);
const MIN_RELATIVE_RADIUS: NoNeg<Float> = noneg_float(0.);

#[derive(Clone)]
pub struct Brain {
    net: Net<Float>,
}

#[derive(Debug, Clone)]
pub struct FoodInfo {
    pub dst: NoNeg<Float>,
    pub direction: Angle<Float>,
    pub relative_radius: NoNeg<Float>,
}

#[derive(Debug, Clone)]
pub struct BugInfo {
    pub dst: NoNeg<Float>,
    pub direction: Angle<Float>,
    pub color: Color,
    pub relative_radius: NoNeg<Float>,
}

#[derive(Debug, Clone)]
pub struct Input {
    pub energy_level: NoNeg<Float>,
    pub energy_capacity: NoNeg<Float>,
    pub rotation: Angle<Float>,
    pub age: NoNeg<Float>,
    pub baby_charge_level: NoNeg<Float>,
    pub baby_charge_capacity: NoNeg<Float>,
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
    /// energy per second
    pub baby_charging_rate: NoNeg<Float>,
}

pub(crate) struct VerboseOutput {
    pub output: Output,
    pub activations: Activations,
}

impl From<Input> for [Float; INPUT_SIZE] {
    fn from(value: Input) -> Self {
        let mut r = [0.; INPUT_SIZE];
        r[input::ENERGY] = (value.energy_level / value.energy_capacity).unwrap();
        r[input::FOOD_DISTANCE] = value
            .nearest_food
            .as_ref()
            .map(|x| (x.dst / value.vision_range).unwrap())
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
        r[input::AGE] = value.age.unwrap();
        r[input::BUG_DISTANCE] = value
            .nearest_bug
            .as_ref()
            .map(|p| (p.dst / value.vision_range).unwrap())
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
        }
        r[input::BUG_RADIUS] = value
            .nearest_bug
            .as_ref()
            .map(|x| relative_radius_to_activation(x.relative_radius))
            .unwrap_or(1.);
        r[input::BABY_CHARGE] =
            value.baby_charge_level.unwrap() / value.baby_charge_capacity.unwrap();
        r.required_to_be_in_range(-1. ..=1.).unwrap()
    }
}

impl From<Arr<Float, OUTPUT_SIZE>> for Output {
    fn from(value: Arr<Float, OUTPUT_SIZE>) -> Self {
        Self {
            velocity: value[output::VELOCITY] * 10.,
            relative_desired_rotation: activation_to_delta_angle(value[output::DESIRED_ROTATION]),
            rotation_velocity: activation_to_noneg_delta_angle(value[output::ROTATION_VELOCITY]),
            baby_charging_rate: NoNeg::wrap(
                math::fit_into_range_inclusive(
                    value[output::BABY_CHARGING_RATE].abs(),
                    0. ..=1.,
                    0. ..=10.,
                )
                .unwrap(),
            )
            .unwrap(),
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

    pub(crate) fn proceed(&self, input: Input) -> Output {
        self.net
            .proceed(&input.into(), normalizers::fast_fake_sigmoid)
            .into()
    }

    /// Raw output activations for an already encoded input vector.
    pub(crate) fn proceed_raw(&self, input: &[Float; INPUT_SIZE]) -> [Float; OUTPUT_SIZE] {
        let out = self.net.proceed(input, normalizers::fast_fake_sigmoid);
        std::array::from_fn(|i| out[i])
    }

    pub(crate) fn proceed_verbosely(&self, input: Input) -> VerboseOutput {
        let i = input.into();
        let (r0, r1) = self
            .net
            .proceed_verbosely(&i, normalizers::fast_fake_sigmoid);
        VerboseOutput {
            output: r1.clone().into(),
            activations: (i, *r0, *r1),
        }
    }
}
