use crate::range::Range;
use rand::distr::uniform::{SampleRange, SampleUniform};
use std::{
    error::Error,
    fmt::{Debug, Display},
    ops::RangeBounds,
    time::Duration,
};

pub type Float = f32;
/// Mathematical constants of [`Float`].
pub use std::f32::consts as float_consts;

pub(crate) fn normalize<const SIZE: usize>(v: [Float; SIZE]) -> [Float; SIZE] {
    let max = v.iter().cloned().reduce(Float::max).unwrap();
    v.map(|x| x / max)
}

pub(crate) fn normalize_opt<const SIZE: usize>(v: [Option<Float>; SIZE]) -> [Option<Float>; SIZE] {
    let max = v
        .iter()
        .cloned()
        .filter_map(|x| x)
        .reduce(Float::max)
        .unwrap();
    v.map(|x| x.map(|x| x / max))
}

pub(crate) fn sample_range_from_range<T: SampleUniform + PartialOrd>(
    r: Range<T>,
) -> impl SampleRange<T> {
    r.start..r.end
}

pub fn pretty_duration(duration: Duration) -> String {
    if duration > Duration::from_secs(60 * 60 * 24) {
        return format!("{:.2} d", duration.as_secs_f64() / 60. / 60. / 24.);
    } else if duration > Duration::from_secs(60 * 60) {
        return format!("{:.2} h", duration.as_secs_f64() / 60. / 60.);
    } else if duration > Duration::from_secs(60) {
        return format!("{:.2} m", duration.as_secs_f64() / 60.);
    } else if duration > Duration::from_secs(1) {
        return format!("{:.2} s", duration.as_millis() as f64 / 1000.);
    } else if duration > Duration::from_millis(1) {
        return format!("{:.2} ms", duration.as_micros() as f64 / 1000.);
    } else if duration > Duration::from_micros(1) {
        return format!("{:.2} µs", duration.as_nanos() as f64 / 1000.);
    } else {
        return format!("{:.2} ns", duration.as_nanos());
    }
}

#[derive(Debug, Clone)]
pub(crate) struct RequiredToBeInRangeError<T, R> {
    value: T,
    range: R,
}

impl<T, R> Display for RequiredToBeInRangeError<T, R> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        todo!()
    }
}

impl<T: Debug, R: Debug> Error for RequiredToBeInRangeError<T, R> {}

pub(crate) trait RequiredToBeInRange: Sized {
    type RangeItem;
    fn required_to_be_in_range<R: RangeBounds<Self::RangeItem>>(
        self,
        range: R,
    ) -> Result<Self, RequiredToBeInRangeError<Self, R>>;
}

impl RequiredToBeInRange for Float {
    type RangeItem = Float;
    fn required_to_be_in_range<R: RangeBounds<Self::RangeItem>>(
        self,
        range: R,
    ) -> Result<Self, RequiredToBeInRangeError<Self, R>> {
        if range.contains(&self) {
            Ok(self)
        } else {
            Err(RequiredToBeInRangeError {
                value: self,
                range: range,
            })
        }
    }
}

impl<T: PartialOrd, const SIZE: usize> RequiredToBeInRange for [T; SIZE] {
    type RangeItem = T;
    fn required_to_be_in_range<R: RangeBounds<Self::RangeItem>>(
        self,
        range: R,
    ) -> Result<Self, RequiredToBeInRangeError<Self, R>> {
        for v in &self {
            if !range.contains(v) {
                return Err(RequiredToBeInRangeError { value: self, range });
            }
        }
        Ok(self)
    }
}
