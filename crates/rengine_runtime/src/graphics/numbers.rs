//! Numbers of the pictures that really reached the window.

use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

use rengine_ui::graphics::{Numbers, Work};

/// Period that the averages cover.
const WINDOW: Duration = Duration::from_secs(1);
/// Time between two updates, so that a person can read the numbers.
const REFRESH: Duration = Duration::from_millis(500);
/// Pictures in the graph.
const RECENT: usize = 120;
/// Longest delay of a frame that was due. After more than that the editor rested, for example
/// behind another window, and the gap says nothing about its speed.
const DELAY: Duration = Duration::from_millis(50);

/// One picture on its way to the window.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Shown {
    /// Earliest start that the frame limit allowed.
    pub due: Instant,
    /// Start of the work on it, including the wait for the screen.
    pub start: Instant,
    /// The picture was handed over.
    pub end: Instant,
    /// Work of the processor without the wait for the screen.
    pub processor: Duration,
    /// Work of the graphics card on one of the latest frames.
    pub work: Option<Work>,
    /// Pixels that the scene was drawn at.
    pub inner: [u32; 2],
    /// Pixels of the viewport.
    pub outer: [u32; 2],
}

struct Frame {
    end: Instant,
    interval: Duration,
    processor: Duration,
    work: Option<Work>,
}

/// Collects pictures of one device.
#[derive(Default)]
pub(crate) struct Meter {
    frames: VecDeque<Frame>,
    first: Option<Instant>,
    last: Option<Instant>,
    updated: Option<Instant>,
}

impl Meter {
    /// Count a picture. Returns new numbers twice a second, the first ones after a second.
    pub fn add(&mut self, shown: &Shown) -> Option<Numbers> {
        let now = shown.end;
        let last = self.last.replace(now);
        if let Some(last) = last
            && shown.start <= last.max(shown.due) + DELAY
        {
            self.frames.push_back(Frame {
                end: now,
                interval: now.saturating_duration_since(last),
                processor: shown.processor,
                work: shown.work,
            });
        }
        let age = |then: Instant| now.saturating_duration_since(then);
        while self.frames.len() > RECENT && self.frames.front().is_some_and(|f| age(f.end) > WINDOW)
        {
            self.frames.pop_front();
        }
        if age(*self.first.get_or_insert(now)) < WINDOW
            || self.updated.is_some_and(|then| age(then) < REFRESH)
        {
            return None;
        }
        self.updated = Some(now);
        let window: Vec<&Frame> = self.frames.iter().filter(|f| age(f.end) < WINDOW).collect();
        let mut times: Vec<f32> = window.iter().map(|f| ms(f.interval)).collect();
        times.sort_unstable_by(f32::total_cmp);
        let slow = *times.get((times.len() * 99).div_ceil(100).checked_sub(1)?)?;
        let frame = mean(times.iter().copied())?;
        let skipped = self.frames.len().saturating_sub(RECENT);
        Some(Numbers {
            frames: u32::try_from(times.len()).unwrap_or(u32::MAX),
            fps: 1000. / frame.max(f32::EPSILON),
            frame,
            slow,
            processor: mean(window.iter().map(|f| ms(f.processor))),
            work: work(&window),
            inner: shown.inner,
            outer: shown.outer,
            recent: (self.frames.iter().skip(skipped))
                .map(|f| ms(f.interval))
                .collect(),
        })
    }
}

fn ms(time: Duration) -> f32 {
    time.as_secs_f32() * 1000.
}

fn mean(values: impl Iterator<Item = f32>) -> Option<f32> {
    let (sum, count) = values.fold((0., 0.), |(sum, count), v| (sum + v, count + 1.));
    (count > 0.).then_some(sum / count)
}

fn work(frames: &[&Frame]) -> Option<Work> {
    let part =
        |read: fn(&Work) -> f32| mean(frames.iter().filter_map(|f| f.work.as_ref().map(read)));
    Some(Work {
        shadows: part(|w| w.shadows)?,
        scene: part(|w| w.scene)?,
        finish: part(|w| w.finish)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: Duration = Duration::from_millis(1);

    /// A picture that began on time and ended `ms` later.
    fn picture(due: Instant, ms: u32) -> Shown {
        Shown {
            due,
            start: due,
            end: due + MS * ms,
            processor: MS * 2,
            work: Some(Work {
                shadows: 0.,
                scene: 1.5,
                finish: 0.5,
            }),
            inner: [1072, 603],
            outer: [1600, 900],
        }
    }

    /// Feed pictures that take `ms` each without a break. Returns the end and all numbers.
    fn run(meter: &mut Meter, from: Instant, count: u32, ms: u32) -> (Instant, Vec<Numbers>) {
        let mut time = from;
        let mut all = vec![];
        for _ in 0..count {
            let shown = picture(time, ms);
            time = shown.end;
            all.extend(meter.add(&shown));
        }
        (time, all)
    }

    #[test]
    fn numbers_come_after_a_second_and_then_twice_a_second() {
        let mut meter = Meter::default();
        // 10 ms per picture for 3 seconds.
        let (_, all) = run(&mut meter, Instant::now(), 301, 10);
        assert_eq!(all.len(), 5);
        for numbers in &all {
            assert!((numbers.fps - 100.).abs() < 0.1, "{numbers:?}");
            assert!((numbers.frame - 10.).abs() < 0.01);
            assert_eq!(numbers.frames, 100);
            assert_eq!(numbers.processor, Some(2.));
            assert_eq!(numbers.work.map(|w| w.total()), Some(2.));
            assert_eq!((numbers.inner, numbers.outer), ([1072, 603], [1600, 900]));
        }
        assert_eq!(all[0].recent.len(), 100);
        assert_eq!(all[4].recent.len(), RECENT);
    }

    #[test]
    fn one_slow_picture_shows_in_the_slowest_and_hardly_in_the_average() {
        let mut meter = Meter::default();
        let (time, _) = run(&mut meter, Instant::now(), 100, 10);
        let (time, first) = run(&mut meter, time, 1, 60);
        assert!(first.iter().any(|n| n.slow == 60.));
        // Enough for the next update, half a second later.
        let (_, rest) = run(&mut meter, time, 60, 10);
        let numbers = rest.last();
        assert!(numbers.is_some_and(|n| n.slow == 60. && n.frame < 11. && n.fps > 90.));
        // The newest picture is the last one in the graph.
        assert!(numbers.is_some_and(|n| n.recent.last() == Some(&10.)));
        assert_eq!(
            numbers.map(|n| n.recent.iter().filter(|t| **t == 60.).count()),
            Some(1)
        );
    }

    #[test]
    fn a_rest_in_the_background_does_not_count() {
        let mut meter = Meter::default();
        let (time, _) = run(&mut meter, Instant::now(), 150, 10);
        // Another window has the focus, so the next frame is late.
        let after = |rest: u32, due: Instant| Shown {
            due,
            ..picture(due + MS * rest, 10)
        };
        let back = after(60_000, time);
        assert_eq!(meter.add(&back), None, "nothing was measured lately");
        let (time, _) = run(&mut meter, back.end, 30, 10);
        // Refreshes for a remote request, ten times a second.
        let mut late = time;
        let mut all = vec![];
        for _ in 0..10 {
            let mut shown = picture(late, 5);
            shown.start = late + MS * 100;
            shown.end = shown.start + MS * 5;
            late = shown.end;
            all.extend(meter.add(&shown));
        }
        assert!(!all.is_empty());
        for numbers in &all {
            assert!((numbers.frame - 10.).abs() < 0.01, "{numbers:?}");
        }
        assert!(all.iter().all(|n| n.recent.iter().all(|t| *t == 10.)));
        // The last pictures without a rest are older than a second.
        assert_eq!(meter.add(&after(5000, late)), None);
    }

    #[test]
    fn a_device_without_a_clock_leaves_the_work_out() {
        let mut meter = Meter::default();
        let mut time = Instant::now();
        let mut last = None;
        for _ in 0..200 {
            let shown = Shown {
                work: None,
                ..picture(time, 7)
            };
            time = shown.end;
            last = meter.add(&shown).or(last);
        }
        assert!(last.is_some_and(|n| n.work.is_none() && n.processor.is_some()));
    }

    #[test]
    fn thousands_of_pictures_a_second_stay_countable() {
        let mut meter = Meter::default();
        let mut time = Instant::now();
        let mut last = None;
        let step = Duration::from_micros(250);
        for _ in 0..12_000 {
            let mut shown = picture(time, 0);
            shown.end = time + step;
            time = shown.end;
            last = meter.add(&shown).or(last);
        }
        assert!(last.is_some_and(|n| n.frames == 4000 && n.recent.len() == RECENT));
        assert!(meter.frames.len() <= 4001);
    }
}
