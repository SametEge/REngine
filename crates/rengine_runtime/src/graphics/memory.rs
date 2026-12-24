//! Reads the memory of the whole graphics card without holding up a frame.

use std::{
    sync::mpsc,
    time::{Duration, Instant},
};

use rengine_render::{
    gpu::CardId,
    memory::{Meter, Usage},
};

/// Time between two questions.
const INTERVAL: Duration = Duration::from_secs(1);
/// A value without a newer answer for so long is not shown any more.
const STALE: Duration = Duration::from_secs(5);

/// Asks a worker that keeps the connection to the driver.
#[derive(Default)]
pub(crate) struct Reader {
    worker: Option<(mpsc::Sender<CardId>, mpsc::Receiver<Option<Usage>>)>,
    asked: Option<Instant>,
    waiting: bool,
    latest: Option<Usage>,
}

impl Reader {
    /// Latest value for this card, or none if its driver does not tell. Never waits.
    pub fn usage(&mut self, card: &CardId, now: Instant) -> Option<Usage> {
        let (ask, answers) = self.worker.get_or_insert_with(|| start(open));
        for usage in answers.try_iter() {
            self.latest = usage;
            self.waiting = false;
        }
        let age = |then: Instant| now.saturating_duration_since(then);
        if self.asked.is_some_and(|then| age(then) >= STALE) {
            self.latest = None;
        }
        if !self.waiting && self.asked.is_none_or(|then| age(then) >= INTERVAL) {
            self.waiting = ask.send(card.clone()).is_ok();
            self.asked = Some(now);
        }
        self.latest
    }

    /// Another card draws now.
    pub fn forget(&mut self) {
        // Dropping the channels ends the worker, so a late answer cannot be mixed up.
        *self = Self::default();
    }
}

type Read = Box<dyn Fn() -> Option<Usage>>;

fn open(card: &CardId) -> Read {
    let meter = Meter::open(card);
    Box::new(move || meter.as_ref()?.read())
}

fn start(
    open: impl Fn(&CardId) -> Read + Send + 'static,
) -> (mpsc::Sender<CardId>, mpsc::Receiver<Option<Usage>>) {
    let (ask, questions) = mpsc::channel::<CardId>();
    let (answer, answers) = mpsc::channel();
    // Without a thread every question fails, and nothing is shown.
    let _ = std::thread::Builder::new()
        .name("rengine-graphics-memory".into())
        .spawn(move || {
            let mut meter: Option<(CardId, Read)> = None;
            while let Ok(card) = questions.recv() {
                let (_, read) = match meter.take() {
                    Some(same) if same.0 == card => meter.insert(same),
                    _ => meter.insert((card.clone(), open(&card))),
                };
                if answer.send(read()).is_err() {
                    return;
                }
            }
        });
    (ask, answers)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    fn card(device: u32) -> CardId {
        CardId {
            vendor: 1,
            device,
            name: "Card".into(),
        }
    }

    fn usage(used: u64) -> Usage {
        Usage { used, total: 100 }
    }

    /// Ask until the worker has answered, which takes a moment.
    fn wait(reader: &mut Reader, now: Instant, done: impl Fn(&Reader) -> bool) -> Option<Usage> {
        for _ in 0..5000 {
            let usage = reader.usage(&card(7), now);
            if done(reader) {
                return usage;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        None
    }

    #[test]
    fn a_worker_answers_once_a_second_and_a_silent_driver_shows_nothing() {
        // Every read waits for a value of the test.
        let (driver, values) = mpsc::channel::<Option<Usage>>();
        let values = Arc::new(Mutex::new(values));
        let open = move |_: &CardId| -> Read {
            let values = Arc::clone(&values);
            Box::new(move || values.lock().ok()?.recv().ok()?)
        };
        let mut reader = Reader {
            worker: Some(start(open)),
            ..Default::default()
        };
        let answered = |reader: &Reader| !reader.waiting;
        let start = Instant::now();
        assert_eq!(reader.usage(&card(7), start), None);
        assert!(driver.send(Some(usage(7))).is_ok());
        assert_eq!(wait(&mut reader, start, answered), Some(usage(7)));
        // Within the same second nobody asks again.
        assert_eq!(reader.usage(&card(7), start + INTERVAL / 2), Some(usage(7)));
        assert!(!reader.waiting);
        assert_eq!(reader.usage(&card(7), start + INTERVAL), Some(usage(7)));
        assert!(reader.waiting);
        assert!(driver.send(Some(usage(8))).is_ok());
        let next = wait(&mut reader, start + INTERVAL, answered);
        assert_eq!(next, Some(usage(8)));
        // The driver hangs. An old value must not pass for a current one.
        let late = start + INTERVAL * 2;
        assert_eq!(reader.usage(&card(7), late), Some(usage(8)));
        assert_eq!(reader.usage(&card(7), late + STALE), None);
        // It is unloaded and tells nothing any more. The next question follows at once.
        assert!(driver.send(None).is_ok());
        let again = |reader: &Reader| reader.asked == Some(late + STALE);
        assert_eq!(wait(&mut reader, late + STALE, again), None);
        assert!(again(&reader));
    }

    #[test]
    fn a_card_that_does_not_tell_its_memory_shows_nothing() {
        let mut reader = Reader::default();
        let now = Instant::now();
        let mut step = 0;
        while step < 5000 && (reader.waiting || step == 0) {
            assert_eq!(reader.usage(&CardId::default(), now), None);
            std::thread::sleep(Duration::from_millis(2));
            step += 1;
        }
        assert!(!reader.waiting);
        reader.forget();
        assert!(reader.worker.is_none());
    }
}
