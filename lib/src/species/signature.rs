//! Phenotypic signature used to measure how different two individuals are.
//!
//! Raw genes are a poor basis for that: most body genes are unused, several are read through
//! `abs()` or `rem_euclid()`, and many different brain weights produce the same behaviour.
//! So the signature is built from what the genes *express*:
//! - behaviour: brain outputs (only the ones that drive the body) for a fixed set of probe inputs,
//! - body traits: compared on a log scale, so a 10% change means the same for big and small values,
//! - color: compared on a circle, because it is computed with `rem_euclid(1.)`.

use std::sync::LazyLock;

use rand::{Rng, SeedableRng};
use rand_pcg::Pcg64;
use serde::{Deserialize, Serialize};

use crate::{
    brain::{self, input, output, Brain},
    color::Color,
    resources::{Resource, RECIPE_COUNT},
    shape::{BodyShape, Decoration},
    utils::Float,
};

const PROBE_COUNT: usize = 24;
/// Only outputs that drive the body (see [`brain::output::USED`]); the rest are not connected to anything.
const USED_OUTPUTS: usize = brain::output::USED;
const BEHAVIOUR_LEN: usize = PROBE_COUNT * USED_OUTPUTS;
/// size, max age, baby charge capacity, vision range, consumption rates, enzyme levels.
const LOG_TRAITS_LEN: usize = 4 + Resource::COUNT + RECIPE_COUNT;
const COLOR_LEN: usize = 3;
const SIGNATURE_LEN: usize = BEHAVIOUR_LEN + LOG_TRAITS_LEN + COLOR_LEN;

/// Probe situations a bug could encounter, encoded the same way `brain::Input` is.
static PROBES: LazyLock<Vec<[Float; brain::INPUT_SIZE]>> = LazyLock::new(|| {
    let mut rng = Pcg64::seed_from_u64(0x5bec1e5);
    (0..PROBE_COUNT)
        .map(|_| {
            let mut p = [0.; brain::INPUT_SIZE];
            p[input::TOTAL_FILL] = rng.random();
            for r in Resource::ALL {
                p[input::resource_fill(r)] = rng.random::<Float>() * p[input::TOTAL_FILL];
            }
            p[input::GROWTH_FILL] = rng.random();
            p[input::EMBRYO_FILL] = rng.random();
            if rng.random_bool(0.5) {
                p[input::FOOD_DISTANCE] = rng.random();
                p[input::FOOD_DIRECTION] = rng.random_range(-0.5..0.5);
                p[input::FOOD_RADIUS] = rng.random();
                p[input::FOOD_APPETITE] = rng.random();
            } else {
                p[input::FOOD_DISTANCE] = 1.;
                p[input::FOOD_DIRECTION] = 0.;
                p[input::FOOD_RADIUS] = 1.;
            }
            p[input::AGE] = rng.random();
            if rng.random_bool(0.5) {
                p[input::BUG_DISTANCE] = rng.random();
                p[input::BUG_DIRECTION] = rng.random_range(-0.5..0.5);
                p[input::BUG_COLOR_A] = 1.;
                p[input::BUG_COLOR_R] = rng.random();
                p[input::BUG_COLOR_G] = rng.random();
                p[input::BUG_COLOR_B] = rng.random();
                p[input::BUG_RADIUS] = rng.random();
                let shape = BodyShape::ALL[rng.random_range(0..BodyShape::COUNT)];
                if let Some(i) = input::bug_shape(shape) {
                    p[i] = 1.;
                }
                let decoration = Decoration::ALL[rng.random_range(0..Decoration::COUNT)];
                if let Some(i) = input::bug_decoration(decoration) {
                    p[i] = 1.;
                }
            } else {
                p[input::BUG_DISTANCE] = 1.;
                p[input::BUG_RADIUS] = 1.;
            }
            p[input::BEING_DRAINED] = if rng.random_bool(0.1) { 1. } else { 0. };
            p
        })
        .collect()
});

/// Expressed body traits that go into a [`Signature`].
pub(crate) struct Traits<'a> {
    pub size: Float,
    pub max_age_secs: Float,
    pub baby_charge_capacity_per_size: Float,
    pub vision_range: Float,
    pub consumption: [Float; Resource::COUNT],
    pub enzymes: [Float; RECIPE_COUNT],
    pub color: &'a Color,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Signature {
    values: Vec<Float>,
}

impl Default for Signature {
    fn default() -> Self {
        Self {
            values: vec![0.; SIGNATURE_LEN],
        }
    }
}

impl Signature {
    pub(crate) fn new(brain: &Brain, traits: Traits) -> Self {
        let mut values = Vec::with_capacity(SIGNATURE_LEN);
        for probe in PROBES.iter() {
            let out = brain.proceed_raw(probe);
            values.push(out[output::VELOCITY]);
            values.push(out[output::DESIRED_ROTATION]);
            // read through abs()
            values.push(out[output::ROTATION_VELOCITY].abs());
            // signed: negative reabsorbs the embryo
            values.push(out[output::BABY_CHARGING_RATE]);
            for o in output::BABY_CHARGING_RATE + 1..output::USED {
                debug_assert!(output::is_rectified(o));
                values.push(out[o].max(0.));
            }
        }
        let log = |x: Float| (x.abs() + 1e-3).ln();
        values.push(log(traits.size));
        values.push(log(traits.max_age_secs));
        values.push(log(traits.baby_charge_capacity_per_size));
        values.push(log(traits.vision_range));
        values.extend(traits.consumption.iter().map(|x| log(*x)));
        values.extend(traits.enzymes.iter().map(|x| log(*x)));
        values.push(traits.color.r);
        values.push(traits.color.g);
        values.push(traits.color.b);
        debug_assert_eq!(values.len(), SIGNATURE_LEN);
        Self { values }
    }

    /// Phenotypic distance. Each of the three parts (behaviour, body traits, color)
    /// contributes its mean squared difference, so none of them dominates just by having more values.
    /// Average signature of a group (e.g. the centroid of a species).
    /// Colors are averaged on a circle, like they are compared. `None` for an empty group.
    pub fn mean<'a>(signatures: impl IntoIterator<Item = &'a Signature>) -> Option<Signature> {
        let color_start = BEHAVIOUR_LEN + LOG_TRAITS_LEN;
        let mut sums = vec![0.; SIGNATURE_LEN];
        let mut color_sin_cos = [(0., 0.); COLOR_LEN];
        let mut count = 0usize;
        for s in signatures {
            for i in 0..color_start {
                sums[i] += s.values[i];
            }
            for (k, (sin, cos)) in color_sin_cos.iter_mut().enumerate() {
                let angle = s.values[color_start + k] * crate::utils::float_consts::TAU;
                *sin += angle.sin();
                *cos += angle.cos();
            }
            count += 1;
        }
        if count == 0 {
            return None;
        }
        for v in &mut sums[..color_start] {
            *v /= count as Float;
        }
        for (k, (sin, cos)) in color_sin_cos.iter().enumerate() {
            sums[color_start + k] = sin.atan2(*cos).rem_euclid(crate::utils::float_consts::TAU)
                / crate::utils::float_consts::TAU;
        }
        Some(Self { values: sums })
    }

    pub fn distance(&self, other: &Self) -> Float {
        let (a, b) = (&self.values, &other.values);
        let mean_sq = |range: std::ops::Range<usize>, diff: &dyn Fn(Float, Float) -> Float| {
            let n = range.len() as Float;
            range.map(|i| diff(a[i], b[i]).powi(2)).sum::<Float>() / n
        };
        let linear = |x: Float, y: Float| x - y;
        let circular = |x: Float, y: Float| {
            let d = (x - y).abs();
            d.min(1. - d)
        };
        let behaviour = mean_sq(0..BEHAVIOUR_LEN, &linear);
        let traits = mean_sq(BEHAVIOUR_LEN..BEHAVIOUR_LEN + LOG_TRAITS_LEN, &linear);
        let color = mean_sq(BEHAVIOUR_LEN + LOG_TRAITS_LEN..SIGNATURE_LEN, &circular);
        (behaviour + traits + color).sqrt()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn signature(behaviour: Float, color: Float) -> Signature {
        let mut values = vec![behaviour; SIGNATURE_LEN];
        for v in &mut values[BEHAVIOUR_LEN + LOG_TRAITS_LEN..] {
            *v = color;
        }
        Signature { values }
    }

    #[test]
    fn mean_is_linear_for_behaviour_and_circular_for_color() {
        let mean = Signature::mean([&signature(0.2, 0.95), &signature(0.4, 0.05)]).unwrap();
        assert!((mean.values[0] - 0.3).abs() < 1e-6);
        let color = mean.values[SIGNATURE_LEN - 1];
        assert!(color < 1e-6 || color > 1. - 1e-6, "{color}");
        assert!(Signature::mean([]).is_none());
    }
}
