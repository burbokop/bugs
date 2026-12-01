use bugs_lib::color::Color;
use slint::Rgba8Pixel;

pub(crate) fn color_to_slint_rgba_f32_color(c: &Color) -> slint::RgbaColor<f32> {
    slint::RgbaColor {
        alpha: c.a as f32,
        red: c.r as f32,
        green: c.g as f32,
        blue: c.b as f32,
    }
}

pub(crate) fn color_to_slint_rgba8_color(c: &Color) -> Rgba8Pixel {
    Rgba8Pixel {
        r: (c.r * 255.) as u8,
        g: (c.g * 255.) as u8,
        b: (c.b * 255.) as u8,
        a: (c.a * 255.) as u8,
    }
}

/// Rate of events (e.g. simulation steps) over a rolling time window.
pub(crate) struct RateMeter {
    window: std::time::Duration,
    events: std::collections::VecDeque<std::time::Instant>,
    start: std::time::Instant,
}

impl RateMeter {
    pub(crate) fn new(window: std::time::Duration, now: std::time::Instant) -> Self {
        Self {
            window,
            events: Default::default(),
            start: now,
        }
    }

    pub(crate) fn record(&mut self, now: std::time::Instant) {
        self.events.push_back(now);
        self.forget_old(now);
    }

    /// Events per second during the last window. During the first window after creation, the
    /// rate is over the time elapsed so far, so it doesn't start low.
    pub(crate) fn rate(&self, now: std::time::Instant) -> f64 {
        let span = (now - self.start).min(self.window).as_secs_f64();
        if span <= 0. {
            return 0.;
        }
        // old events are dropped only when recording, so skip them here
        let recent = self
            .events
            .iter()
            .rev()
            .take_while(|t| now.duration_since(**t) <= self.window)
            .count();
        recent as f64 / span
    }

    fn forget_old(&mut self, now: std::time::Instant) {
        while self
            .events
            .front()
            .is_some_and(|t| now.duration_since(*t) > self.window)
        {
            self.events.pop_front();
        }
    }
}

/// Counts how many fixed simulation steps are owed for elapsed wall time at a desired rate,
/// carrying fractions of a step over to the next call.
#[derive(Default)]
pub(crate) struct StepClock {
    owed: f64,
}

impl StepClock {
    /// Whole steps owed after `elapsed` more time at `steps_per_second`.
    pub(crate) fn advance(&mut self, elapsed: std::time::Duration, steps_per_second: f64) -> usize {
        self.owed += elapsed.as_secs_f64() * steps_per_second;
        // tolerance so that rounding errors of the sum don't delay whole steps
        let steps = (self.owed + 1e-9).floor();
        self.owed = (self.owed - steps).max(0.);
        steps as usize
    }

    /// Forgets the carried over fraction (e.g. on pause).
    pub(crate) fn reset(&mut self) {
        self.owed = 0.;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn step_clock_gives_desired_rate_regardless_of_callback_timing() {
        // callbacks at an uneven ~60 Hz with a long hiccup, desired 60 and 120 steps per second
        let intervals = [16, 17, 17, 33, 16, 17, 50, 17, 16, 17];
        let total: u64 = intervals.iter().sum();
        for tps in [30., 60., 120., 1920.] {
            let mut clock = StepClock::default();
            let steps: usize = intervals
                .iter()
                .map(|ms| clock.advance(Duration::from_millis(*ms), tps))
                .sum();
            let expected = total as f64 / 1000. * tps;
            assert!(
                (steps as f64 - expected).abs() < 1.,
                "{tps}: {steps} vs {expected}"
            );
        }
    }

    #[test]
    fn step_clock_carries_fractions_and_resets() {
        let mut clock = StepClock::default();
        // 30 steps per second, 20 ms callbacks: 0.6 steps each
        let steps: Vec<_> = (0..5)
            .map(|_| clock.advance(Duration::from_millis(20), 30.))
            .collect();
        assert_eq!(steps, vec![0, 1, 0, 1, 1]);
        clock.reset();
        assert_eq!(clock.advance(Duration::from_millis(20), 30.), 0);
    }

    #[test]
    fn rate_meter_averages_over_window() {
        let start = Instant::now();
        let mut meter = RateMeter::new(Duration::from_secs(1), start);
        // jittery intervals averaging 30 per second for 2 seconds
        let mut t = start;
        for i in 0..60 {
            t += Duration::from_millis(if i % 2 == 0 { 20 } else { 46 } + 1);
            meter.record(t);
        }
        let rate = meter.rate(t);
        assert!((rate - 30.).abs() < 1.5, "{rate}");
        // no events (pause): decays to 0 after a window
        assert_eq!(meter.rate(t + Duration::from_millis(1100)), 0.);
    }

    #[test]
    fn rate_meter_is_not_low_during_first_window() {
        let start = Instant::now();
        let mut meter = RateMeter::new(Duration::from_secs(1), start);
        for i in 1..=10 {
            meter.record(start + Duration::from_millis(33 * i));
        }
        let rate = meter.rate(start + Duration::from_millis(330));
        assert!((rate - 30.3).abs() < 0.5, "{rate}");
    }
}
