//! Simple kinematics shared by bugs and food: mass, drag, thrust.
//!
//! Every object has a linear drag force `-c * v` with `c` proportional to its size. Bugs also
//! push themselves with a thrust force `c * v_target`, so their terminal velocity is `v_target`.
//! With `k = c / m` the velocity relaxes exponentially towards the terminal one:
//! `v(t) = v_target + (v0 - v_target) * exp(-k t)`. This is integrated exactly, so it stays
//! stable for any step length (fast simulation speeds use long steps).

use crate::{shape::V2, utils::Float};

/// Drag of a bug body per unit of its outline facing the motion directly (see
/// [`crate::shape::BodyGeometry`]). Calibrated so a founder (a capsule half as wide as long,
/// 24 long) has a forward drag of 120, which relaxes its velocity with a time constant of
/// ~0.1..0.9 seconds depending on how full it is.
pub const BODY_DRAG: Float = 10.66;
/// Linear drag coefficient of food per unit of its radius. Food of amount 1 glides with a time
/// constant of ~0.5 seconds, larger food glides longer.
pub const FOOD_DRAG_PER_RADIUS: Float = 0.7;
/// Fraction of an overlap removed in one step by moving the colliding objects apart.
pub const POSITION_CORRECTION: Float = 0.8;
/// Overlap allowed without a correction. Without it an overlap shrinks geometrically but
/// never disappears, and touching food would never fall asleep.
pub const SLOP: Float = 0.01;
/// Fraction of the approaching speed objects bounce off with.
pub const RESTITUTION: Float = 0.;
/// Food of the same resource closer than this fraction of the average radius attracts, by
/// default (a world rule, see [`crate::environment::Rules::food_attraction_range`]).
pub const FOOD_ATTRACTION_RANGE: Float = 0.1;
/// Acceleration of the lighter of two attracting food items when they touch; it falls off with
/// the inverse square of the distance between their centers.
pub const FOOD_ATTRACTION: Float = 2.;
/// Objects lighter than this are treated as if they had this mass.
pub const MIN_MASS: Float = 1e-3;
/// Food slower than this stops (falls asleep): it no longer moves and is not checked for
/// collisions with other sleeping food.
pub const SLEEP_SPEED: Float = 0.05;

/// Advances a velocity relaxing towards `target` at rate `k` (drag coefficient / mass) for `dt`
/// seconds. Returns the new velocity and the displacement during the step (the integral of
/// `target + (v - target) * exp(-k t)`).
#[inline]
pub fn relax(v: V2, target: V2, k: Float, dt: Float) -> (V2, V2) {
    Relaxation::new(k, dt).apply(v, target)
}

/// [`relax`] with the exponential computed once, for several quantities relaxing at the same
/// rate.
#[derive(Debug, Clone, Copy)]
pub struct Relaxation {
    decay: Float,
    glide: Float,
    dt: Float,
}

impl Relaxation {
    #[inline]
    pub fn new(k: Float, dt: Float) -> Self {
        let decay = (-k * dt).exp();
        let glide = if k * dt > 1e-9 { (1. - decay) / k } else { dt };
        Self { decay, glide, dt }
    }

    #[inline]
    pub fn apply(&self, v: V2, target: V2) -> (V2, V2) {
        let excess = v - target;
        (
            target + excess * self.decay,
            target * self.dt + excess * self.glide,
        )
    }

    #[inline]
    pub fn apply_scalar(&self, v: Float, target: Float) -> (Float, Float) {
        let excess = v - target;
        (
            target + excess * self.decay,
            target * self.dt + excess * self.glide,
        )
    }
}

/// Force (or torque) driving one degree of freedom with `drag` and `inertia` from velocity `v0`
/// towards `wanted`: the one keeping `wanted` against drag plus the one reaching it within
/// `response` seconds, at most `max` in magnitude, and never so much that the velocity would
/// pass `wanted` within the step `relaxation` (rate `drag / inertia`) covers: long steps would
/// oscillate otherwise.
pub fn drive(
    v0: Float,
    wanted: Float,
    drag: Float,
    inertia: Float,
    response: Float,
    max: Float,
    relaxation: &Relaxation,
) -> Float {
    let mut force = drag * wanted + inertia * (wanted - v0) / response;
    // the fraction of the way to the terminal velocity covered in the step
    let reach = 1. - relaxation.decay;
    if reach > 0. {
        let limit = drag * (v0 + (wanted - v0) / reach);
        if (wanted >= v0 && force > limit) || (wanted < v0 && force < limit) {
            force = limit;
        }
    }
    force.clamp(-max, max)
}

#[cfg(test)]
mod tests {
    use super::*;
    use approx::assert_abs_diff_eq;

    #[test]
    fn relax_reaches_target_and_is_exact() {
        // free gliding: v0 / k is the total distance
        let (mut v, mut x) = (V2::new(2., 0.), V2::ZERO);
        for _ in 0..1000 {
            let (nv, d) = relax(v, V2::ZERO, 4., 0.01);
            v = nv;
            x += d;
        }
        assert_abs_diff_eq!(x.x, 0.5, epsilon = 1e-6);
        // one long step equals many short ones
        let (v1, d1) = relax(V2::new(2., 1.), V2::new(-1., 0.), 3., 1.);
        let (mut v2, mut d2) = (V2::new(2., 1.), V2::ZERO);
        for _ in 0..100 {
            let (nv, d) = relax(v2, V2::new(-1., 0.), 3., 0.01);
            v2 = nv;
            d2 += d;
        }
        assert_abs_diff_eq!(v1.x, v2.x, epsilon = 1e-12);
        assert_abs_diff_eq!(d1.x, d2.x, epsilon = 1e-12);
        assert_abs_diff_eq!(d1.y, d2.y, epsilon = 1e-12);
        // a huge rate is stable: the target is reached immediately
        let (v, _) = relax(V2::new(100., 0.), V2::new(1., 0.), 1e6, 0.1);
        assert_abs_diff_eq!(v.x, 1.);
    }
}
