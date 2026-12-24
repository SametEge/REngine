//! Threads that load drivers and open devices.
//!
//! A driver can take seconds, hang or panic. Only binding the window happens elsewhere, on
//! the thread of the event loop.

use std::{
    io,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::mpsc,
    time::{Duration, Instant},
};

use rengine_render::gpu::{self, Connection, Driver};
use rengine_ui::graphics::Card;
use winit::dpi::PhysicalSize;

use super::{Job, Retired, Screen, Ticket, convert, guard::Guard};

/// Longest wait for the first picture of a device whose driver answers. The person uses the panels
/// meanwhile, or the device before it.
const LIMIT: Duration = Duration::from_secs(60);
/// Longest wait for a device at the end of the program. Windows ends what is left of it.
const FAREWELL: Duration = Duration::from_millis(300);

/// What a worker has to say.
pub(crate) enum Event {
    /// The drivers for this job are loaded. The window has to be bound to them next.
    Loaded(Job, Driver),
    /// The driver works, but the card has so much to do that the first picture has to wait.
    Busy(u32),
    /// The device for the job with this number drew its first picture.
    Opened(u32, Box<Screen>),
    /// There is no device for the job with this number.
    Failed(u32, String),
    /// Graphics cards of this computer.
    Cards(Vec<Card>),
}

/// Load the drivers for a job. The previous device ends before that, because Direct3D has only
/// one device per card and does not give out a lost one again.
pub(crate) fn load(
    job: Job,
    previous: Option<Retired>,
    guard: Guard,
    send: impl FnOnce(Event) + Send + 'static,
) -> io::Result<()> {
    spawn("rengine-gpu-load", move || {
        drop_quietly(previous);
        let number = job.number;
        send(attempt(number, || {
            guard.arm(convert::api(job.attempt.api));
            let driver = job.attempt.load();
            Ok(Event::Loaded(job, driver))
        }));
    })
}

/// Open the device and let it draw a first picture.
///
/// `window` has its size if no other device draws into it. The new one takes it over here then,
/// because a driver needs much longer for that than for a frame.
pub(crate) fn open(
    job: Job,
    connection: Connection,
    window: Option<(PhysicalSize<u32>, Ticket)>,
    send: impl Fn(Event) + Send + 'static,
) -> io::Result<()> {
    spawn("rengine-gpu-startup", move || {
        send(attempt(job.number, || {
            let busy = || send(Event::Busy(job.number));
            let gpu = pollster::block_on(connection.open_within(job.quality, LIMIT, busy));
            let gpu = gpu.map_err(|error| error.to_string())?;
            let mut screen = Screen::new(gpu, job.quality).map_err(|fault| fault.to_string())?;
            if let Some((size, ticket)) = window
                && ticket.valid()
            {
                screen.resize(size).map_err(|fault| fault.to_string())?;
            }
            Ok(Event::Opened(job.number, Box::new(screen)))
        }));
    })
}

/// Look for graphics cards. The drivers of the interfaces in `skip` do not load.
pub(crate) fn search(
    skip: Vec<gpu::Api>,
    guard: Guard,
    send: impl FnOnce(Event) + Send + 'static,
) -> io::Result<()> {
    spawn("rengine-gpu-search", move || {
        let mut cards = vec![];
        for &api in gpu::Api::NATIVE.iter().filter(|api| !skip.contains(api)) {
            // One interface at a time, because the guard has to know whose driver it was.
            let others: Vec<_> = (gpu::Api::NATIVE.iter().copied())
                .filter(|other| *other != api)
                .collect();
            guard.arm(convert::api(api));
            let found = catch_unwind(|| gpu::cards(&others));
            guard.clear(convert::api(api));
            merge(&mut cards, found.unwrap_or_default());
        }
        send(Event::Cards(cards.iter().map(convert::card).collect()));
    })
}

/// Add the cards of another interface, the fastest kind first.
fn merge(cards: &mut Vec<gpu::Card>, found: Vec<gpu::Card>) {
    for card in found {
        match cards.iter_mut().find(|known| known.id.matches(&card.id)) {
            Some(known) => {
                known.kind = known.kind.min(card.kind);
                known.apis.extend(card.apis);
            }
            None => cards.push(card),
        }
    }
    cards.sort_by_key(|card| card.kind);
}

/// End something of a device without waiting for it.
pub(crate) fn dispose(rest: Retired) {
    // Without a thread the closure is dropped here, and the remains with it.
    let _ = spawn("rengine-gpu-end", move || drop_quietly(Some(rest)));
}

/// The last device ends while the program does.
pub(crate) struct Farewell {
    since: Instant,
    done: mpsc::Receiver<()>,
}

/// Do the last work with a device on another thread. Whoever closes the window waits neither for
/// a busy card nor for a driver that does not answer any more.
pub(crate) fn end(work: impl FnOnce() + Send + 'static) -> Farewell {
    let (sender, done) = mpsc::channel();
    // Without a thread the closure is dropped here, and the device with it.
    let _ = spawn("rengine-gpu-end", move || {
        let _ = catch_unwind(AssertUnwindSafe(work));
        let _ = sender.send(());
    });
    Farewell {
        since: Instant::now(),
        done,
    }
}

impl Farewell {
    /// Give the device the rest of its time. Everything else may end meanwhile.
    pub fn wait(self) {
        let left = FAREWELL.saturating_sub(self.since.elapsed());
        let _ = self.done.recv_timeout(left);
    }
}

fn spawn(name: &str, work: impl FnOnce() + Send + 'static) -> io::Result<()> {
    let thread = std::thread::Builder::new().name(name.into());
    thread.spawn(work).map(drop)
}

fn attempt(number: u32, work: impl FnOnce() -> Result<Event, String>) -> Event {
    match catch_unwind(AssertUnwindSafe(work)) {
        Ok(Ok(event)) => event,
        Ok(Err(error)) => Event::Failed(number, error),
        Err(_) => Event::Failed(number, "the driver stopped a command".into()),
    }
}

/// wgpu panics if the last work of a device never ends.
fn drop_quietly(rest: Option<Retired>) {
    let _ = catch_unwind(AssertUnwindSafe(|| drop(rest)));
}

#[cfg(test)]
mod tests {
    use super::*;
    type Test = Result<(), Box<dyn std::error::Error>>;

    #[test]
    fn a_panic_in_a_driver_becomes_a_failed_attempt() {
        let failed = |event| match event {
            Event::Failed(number, error) => Some((number, error)),
            _ => None,
        };
        let refused = attempt(4, || Err("no card".into()));
        assert_eq!(failed(refused), Some((4, "no card".into())));
        let broken = attempt(5, || {
            let nothing: &[u32] = &[];
            Err(nothing[std::hint::black_box(0)].to_string())
        });
        let text = "the driver stopped a command";
        assert_eq!(failed(broken), Some((5, text.into())));
    }

    #[test]
    fn the_end_of_the_program_waits_shortly_for_a_device_and_not_for_a_busy_card() -> Test {
        // A free card is done long before the time is over, also if its driver fails.
        for broken in [false, true] {
            let begin = Instant::now();
            end(move || {
                let nothing: &[u32] = &[];
                let _ = broken.then(|| nothing[std::hint::black_box(0)]);
            })
            .wait();
            assert!(begin.elapsed() < FAREWELL, "{:?}", begin.elapsed());
        }
        let (hold, held) = mpsc::channel::<()>();
        let begin = Instant::now();
        let device = end(move || {
            let _ = held.recv();
        });
        // The files of the person are written in this time, so it does not add to the wait.
        std::thread::sleep(FAREWELL / 2);
        device.wait();
        let took = begin.elapsed();
        assert!(took >= FAREWELL && took < FAREWELL * 3, "{took:?}");
        hold.send(())?;
        Ok(())
    }

    #[test]
    fn the_remains_of_a_device_end_on_another_thread_even_with_a_panic() -> Test {
        struct Rest(mpsc::Sender<Option<String>>);
        impl Drop for Rest {
            fn drop(&mut self) {
                let thread = std::thread::current().name().map(str::to_owned);
                let _ = self.0.send(thread);
                let nothing: &[u32] = &[];
                let _ = nothing[std::hint::black_box(0)];
            }
        }
        let (sender, dropped) = mpsc::channel();
        dispose(Box::new(Rest(sender)));
        let thread = dropped.recv_timeout(Duration::from_secs(10))?;
        assert_eq!(thread.as_deref(), Some("rengine-gpu-end"));
        Ok(())
    }
}
