//! When to show each picture, so that they follow one another as evenly as they were taken, however unevenly they arrive.

use std::time::{Duration, Instant};

/// Seconds that pictures are held back at most.
const MOST: f64 = 0.1;
/// Seconds over which arrivals are looked at. They are forgotten after one to two of these.
const WHILE: f64 = 5.0;
/// How much faster than it was taken a stream may run to make up for time held back. Nobody sees that.
const FASTER: f64 = 0.02;

/// The clocks of the two computers tell different times, so all that counts is how much the difference between them seems
/// to change: that is what the way here takes. All times are in seconds.
pub(crate) struct Playout {
    start: Instant,
    /// How long pictures took lately, at least and at most, and in the while before that.
    lately: (f64, f64),
    before: (f64, f64),
    since: f64,
    /// Pictures are shown this long after they were taken.
    after: f64,
    /// When the last one was taken, and when it arrived.
    last: Option<(f64, f64)>,
}

/// Nothing yet, for the least and the most.
const NONE: (f64, f64) = (f64::INFINITY, f64::NEG_INFINITY);

impl Playout {
    pub fn new(start: Instant) -> Self {
        Self { start, lately: NONE, before: NONE, since: 0.0, after: f64::NEG_INFINITY, last: None }
    }

    /// When to show a picture that has just arrived. `taken_us` is when it was taken, by the other clock.
    pub fn show_at(&mut self, taken_us: u64, now: Instant) -> Instant {
        let (taken, arrived) = (taken_us as f64 / 1e6, now.duration_since(self.start).as_secs_f64());
        if self.last.is_some_and(|(last, _)| taken < last) {
            // Another stream, with a clock that started anew.
            *self = Self { since: arrived, ..Self::new(self.start) };
        }
        let elapsed = self.last.map_or(0.0, |(_, last)| arrived - last);
        self.last = Some((taken, arrived));

        let took = arrived - taken;
        if arrived - self.since > WHILE {
            (self.before, self.lately, self.since) = (self.lately, NONE, arrived);
        }
        self.lately = (self.lately.0.min(took), self.lately.1.max(took));
        let (least, most) = (self.lately.0.min(self.before.0), self.lately.1.max(self.before.1));
        // Late enough for the slowest of them. Up at once, as this one is late already, and down little by little.
        self.after = (self.after - elapsed * FASTER).max(most.min(least + MOST));
        now + Duration::from_secs_f64((taken + self.after - arrived).clamp(0.0, MOST))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EACH: f64 = 1.0 / 60.0;

    /// Shows a stream whose pictures take `way(number)` seconds to get here. How long after it was taken each is shown.
    fn show(count: u32, way: impl Fn(u32) -> f64) -> Vec<f64> {
        let start = Instant::now();
        let mut playout = Playout::new(start);
        let mut last = 0.0f64;
        (0..count)
            .map(|number| {
                let taken = 100.0 + f64::from(number) * EACH;
                // One never overtakes another.
                last = last.max(taken + way(number));
                let shown = playout.show_at((taken * 1e6) as u64, start + Duration::from_secs_f64(last));
                shown.duration_since(start).as_secs_f64() - taken
            })
            .collect()
    }

    /// The part of the pictures that come more than 4 ms sooner or later after the one before than they were taken.
    fn uneven(shown: &[f64]) -> f64 {
        shown.windows(2).filter(|pair| (pair[1] - pair[0]).abs() > 0.004).count() as f64 / shown.len() as f64
    }

    /// Up to 25 ms more for some than for others, with no pattern to it.
    fn wireless(number: u32) -> f64 {
        0.03 + f64::from(number.wrapping_mul(2_654_435_761) >> 16) / 65536.0 * 0.025
    }

    #[test]
    fn pictures_that_arrive_unevenly_are_shown_evenly() {
        let arrivals: Vec<f64> = (0..3600).map(wireless).collect();
        let shown = show(3600, wireless);
        assert!(uneven(&arrivals) > 0.5);
        assert!(uneven(&shown[60..]) < 0.01, "{:.3} of them are uneven", uneven(&shown[60..]));
        assert!(shown.iter().all(|after| *after < 0.06), "held back for too long");
    }

    #[test]
    fn a_good_line_costs_no_time() {
        let shown = show(600, |_| 0.02);
        assert!(shown.iter().all(|after| (after - 0.02).abs() < 0.001));
    }

    #[test]
    fn after_a_hiccup_it_catches_up_unseen() {
        // One picture is stuck for half a second, and those behind it with it.
        let shown = show(3600, |number| if number == 600 { 0.5 } else { 0.02 });
        assert!(shown[700..].iter().all(|after| *after < 0.13), "too far behind");
        assert!(uneven(&shown[700..]) == 0.0);
        assert!(shown[3599] < 0.022, "still {:.3} s behind", shown[3599]);
    }

    #[test]
    fn a_clock_that_starts_anew_does_no_harm() {
        let start = Instant::now();
        let mut playout = Playout::new(start);
        for (taken_ms, arrived_ms) in [(900_000, 0), (900_016, 16), (5, 100), (21, 116)] {
            let arrived = start + Duration::from_millis(arrived_ms);
            let held = playout.show_at(taken_ms * 1000, arrived) - arrived;
            assert!(held < Duration::from_millis(1), "held back for {held:?}");
        }
    }
}
