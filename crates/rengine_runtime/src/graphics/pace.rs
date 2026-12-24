//! When to draw the next frame.

use std::time::{Duration, Instant};

/// Time between the starts of two frames. Zero without a limit.
pub(crate) fn period(limit: Option<u16>) -> Duration {
    limit.map_or(Duration::ZERO, |fps| {
        Duration::from_secs(1) / u32::from(fps.max(1))
    })
}

/// Earliest start of the frame after one that was due at `due` and began at `start`.
///
/// A computer always wakes up a little late. That does not add up here, so the limit is what
/// a person sees. Time that a slow frame or a rest took is not caught up.
pub(crate) fn after(due: Instant, start: Instant, period: Duration) -> Instant {
    let next = due + period;
    if next < start { start + period } else { next }
}

#[cfg(test)]
mod tests {
    use super::*;

    const US: Duration = Duration::from_micros(1);

    /// Count frames in one second if each takes `work` and every wake-up is `late`.
    fn frames(limit: Option<u16>, work: Duration, late: Duration) -> u32 {
        let begin = Instant::now();
        let end = begin + Duration::from_secs(1);
        let (mut due, mut now, mut count) = (begin, begin, 0);
        while now < end {
            // Waiting sleeps too long. Without waiting the frame begins at once.
            let start = if due > now { due + late } else { now };
            due = after(due, start, period(limit));
            now = start + work;
            count += 1;
        }
        count
    }

    #[test]
    fn the_limit_is_reached_although_every_wake_up_is_late() {
        for (limit, expected) in [
            (30, 30..=31),
            (60, 60..=61),
            (144, 144..=145),
            (240, 240..=241),
        ] {
            let count = frames(Some(limit), US * 1500, US * 700);
            assert!(expected.contains(&count), "{limit}: {count}");
        }
    }

    #[test]
    fn a_slow_scene_draws_without_a_break_and_without_a_limit_nothing_waits() {
        assert_eq!(frames(Some(60), US * 25_000, US * 700), 40);
        assert_eq!(frames(None, US * 2000, US * 700), 500);
        assert_eq!(period(Some(0)), Duration::from_secs(1));
    }

    #[test]
    fn lost_time_is_not_caught_up() {
        let due = Instant::now();
        let step = period(Some(100));
        // One period late or less keeps the rhythm.
        assert_eq!(after(due, due + step / 2, step), due + step);
        // After a rest of a minute one frame follows, not six thousand.
        let start = due + Duration::from_secs(60);
        assert_eq!(after(due, start, step), start + step);
    }
}
