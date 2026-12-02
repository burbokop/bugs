use super::Angle;
use crate::range::RangeInclusive;

pub trait Sqr {
    type Output;
    fn sqr(self) -> Self::Output;
}

impl Sqr for f32 {
    type Output = f32;
    fn sqr(self) -> Self::Output {
        self * self
    }
}

impl Sqr for f64 {
    type Output = f64;
    fn sqr(self) -> Self::Output {
        self * self
    }
}

pub trait Sqrt {
    type Output;
    fn sqrt(self) -> Self::Output;
}

impl Sqrt for f32 {
    type Output = f32;

    fn sqrt(self) -> Self::Output {
        f32::sqrt(self)
    }
}

impl Sqrt for f64 {
    type Output = f64;

    fn sqrt(self) -> Self::Output {
        f64::sqrt(self)
    }
}

pub trait Cos {
    type Output;
    fn cos(self) -> Self::Output;
}

impl Cos for f32 {
    type Output = f32;

    fn cos(self) -> Self::Output {
        f32::cos(self)
    }
}

impl Cos for f64 {
    type Output = f64;

    fn cos(self) -> Self::Output {
        f64::cos(self)
    }
}

pub trait Sin {
    type Output;
    fn sin(self) -> Self::Output;
}

impl Sin for f32 {
    type Output = f32;

    fn sin(self) -> Self::Output {
        f32::sin(self)
    }
}

impl Sin for f64 {
    type Output = f64;

    fn sin(self) -> Self::Output {
        f64::sin(self)
    }
}

pub trait Atan2<Rhs = Self> {
    type Output;
    fn atan2(self, rhs: Rhs) -> Angle<Self::Output>;
}

impl Atan2 for f32 {
    type Output = f32;

    fn atan2(self, rhs: Self) -> Angle<Self::Output> {
        Angle::from_radians(f32::atan2(self, rhs))
    }
}

impl Atan2 for f64 {
    type Output = f64;

    fn atan2(self, rhs: Self) -> Angle<Self::Output> {
        Angle::from_radians(f64::atan2(self, rhs))
    }
}

pub trait RemEuclid<Rhs = Self> {
    type Output;
    fn rem_euclid(self, rhs: Rhs) -> Self::Output;
}

/// Fast paths of `rem_euclid` and `%` for values within two periods (the usual case for angles),
/// avoiding `fmod`. Results are bit-identical to the standard functions:
/// - within `[0, rhs)` both return the value unchanged,
/// - within `(-rhs, 0)` `rem_euclid` returns `value + rhs`, which is computed the same way,
/// - within `[rhs, 2 * rhs)` and `(-2 * rhs, -rhs]` the results are `value ∓ rhs`, which is exact
///   (Sterbenz lemma), as is `fmod`.
///
/// `-rhs` itself is left to the standard functions, which return `-0.0` there.
macro_rules! fast_rem_impls {
    ($t:ty) => {
        impl RemEuclid for $t {
            type Output = $t;

            #[inline]
            fn rem_euclid(self, rhs: Self) -> Self::Output {
                if rhs > 0. {
                    if self >= 0. && self < rhs {
                        return self;
                    } else if self > -rhs && self < 0. {
                        return self + rhs;
                    } else if self >= rhs && self < rhs * 2. {
                        return self - rhs;
                    }
                }
                <$t>::rem_euclid(self, rhs)
            }
        }

        impl RemTruncated for $t {
            type Output = $t;

            #[inline]
            fn rem_truncated(self, rhs: Self) -> Self::Output {
                if rhs > 0. {
                    if self > -rhs && self < rhs {
                        return self;
                    } else if self >= rhs && self < rhs * 2. {
                        return self - rhs;
                    } else if self > -rhs * 2. && self < -rhs {
                        return self + rhs;
                    }
                }
                self % rhs
            }
        }
    };
}

fast_rem_impls!(f32);
fast_rem_impls!(f64);

/// Remainder with the sign of the dividend, like `%`.
pub trait RemTruncated<Rhs = Self> {
    type Output;
    fn rem_truncated(self, rhs: Rhs) -> Self::Output;
}

pub trait Abs {
    type Output;
    fn abs(self) -> Self::Output;
}

impl Abs for f32 {
    type Output = f32;

    fn abs(self) -> Self::Output {
        f32::abs(self)
    }
}

impl Abs for f64 {
    type Output = f64;

    fn abs(self) -> Self::Output {
        f64::abs(self)
    }
}

pub(crate) trait Floor {
    type Output;
    fn floor(self) -> Self::Output;
}

impl Floor for f32 {
    type Output = f32;

    fn floor(self) -> Self::Output {
        f32::floor(self)
    }
}

impl Floor for f64 {
    type Output = f64;

    fn floor(self) -> Self::Output {
        f64::floor(self)
    }
}

pub(crate) trait Clamp: Sized {
    type Output;
    fn clamp<R: Into<RangeInclusive<Self>>>(self, range: R) -> Self::Output;
}

impl Clamp for f32 {
    type Output = f32;

    fn clamp<R: Into<RangeInclusive<Self>>>(self, range: R) -> Self::Output {
        let range: RangeInclusive<Self> = range.into();
        f32::clamp(self, range.start, range.end)
    }
}

impl Clamp for f64 {
    type Output = f64;

    fn clamp<R: Into<RangeInclusive<Self>>>(self, range: R) -> Self::Output {
        let range: RangeInclusive<Self> = range.into();
        f64::clamp(self, range.start, range.end)
    }
}

pub trait Zero {
    fn zero() -> Self;
}

impl Zero for f32 {
    fn zero() -> Self {
        0.
    }
}

impl Zero for f64 {
    fn zero() -> Self {
        0.
    }
}

pub trait One {
    fn one() -> Self;
}

impl One for f32 {
    fn one() -> Self {
        1.
    }
}

impl One for f64 {
    fn one() -> Self {
        1.
    }
}

pub(crate) trait MinusOne {
    fn minus_one() -> Self;
}

impl MinusOne for f32 {
    fn minus_one() -> Self {
        -1.
    }
}

impl MinusOne for f64 {
    fn minus_one() -> Self {
        -1.
    }
}

pub trait Two {
    fn two() -> Self;
}

impl Two for f32 {
    fn two() -> Self {
        2.
    }
}

impl Two for f64 {
    fn two() -> Self {
        2.
    }
}

pub trait Pi {
    fn pi() -> Self;
}

impl Pi for f32 {
    fn pi() -> Self {
        std::f32::consts::PI
    }
}

impl Pi for f64 {
    fn pi() -> Self {
        std::f64::consts::PI
    }
}

pub trait IsNeg {
    fn is_neg(&self) -> bool;
}

impl IsNeg for f32 {
    fn is_neg(&self) -> bool {
        *self < 0.
    }
}

impl IsNeg for f64 {
    fn is_neg(&self) -> bool {
        *self < 0.
    }
}

pub(crate) trait RadToDeg {
    type Output;
    fn rad_to_deg(self) -> Self::Output;
}

impl RadToDeg for f32 {
    type Output = f32;

    fn rad_to_deg(self) -> Self::Output {
        self / std::f32::consts::PI * 180.
    }
}

impl RadToDeg for f64 {
    type Output = f64;

    fn rad_to_deg(self) -> Self::Output {
        self / std::f64::consts::PI * 180.
    }
}

pub(crate) trait DegToRad {
    type Output;
    fn deg_to_rad(self) -> Self::Output;
}

impl DegToRad for f32 {
    type Output = f32;

    fn deg_to_rad(self) -> Self::Output {
        self / 180. * std::f32::consts::PI
    }
}

impl DegToRad for f64 {
    type Output = f64;

    fn deg_to_rad(self) -> Self::Output {
        self / 180. * std::f64::consts::PI
    }
}

#[cfg(test)]
mod rem_tests {
    use super::{RemEuclid, RemTruncated};
    use rand::{Rng, SeedableRng};

    #[test]
    fn fast_rem_paths_are_bit_identical_to_std() {
        let period = std::f64::consts::PI * 2.;
        let mut rng = rand_pcg::Pcg64::seed_from_u64(3);
        let mut values: Vec<f64> = (0..1_000_000)
            .map(|_| rng.random_range(-5. * period..5. * period))
            .collect();
        for k in -4..=4 {
            let edge = period * k as f64;
            values.extend([edge, edge.next_up(), edge.next_down()]);
        }
        values.extend([
            0.,
            -0.,
            f64::MIN_POSITIVE,
            -f64::MIN_POSITIVE,
            f64::NAN,
            f64::INFINITY,
        ]);
        for v in values {
            let euclid = RemEuclid::rem_euclid(v, period);
            assert_eq!(
                euclid.to_bits(),
                f64::rem_euclid(v, period).to_bits(),
                "rem_euclid {v:e}"
            );
            assert_eq!(
                v.rem_truncated(period).to_bits(),
                (v % period).to_bits(),
                "% {v:e}"
            );
        }
    }
}
