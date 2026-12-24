//! Threads of the local connection. None of them touches the project.
//!
//! One thread waits for programs, and every connection gets a thread that reads its questions,
//! passes them on to the editor and does the slow part of the work. A program that hangs or
//! asks without end therefore never holds up a frame.

use std::{
    io,
    path::PathBuf,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

use rengine_mcp::{
    Agent,
    link::{Closer, Guest, Listener, Reply, Request},
    tools::Call,
};
use rengine_ui::connect::What;
use uuid::Uuid;

use super::{Done, Message, Work, kind};

pub(super) const BLOCKED: &str =
    "Could not open the connection for AI programs. Switch it off and on again.";
/// Connections at the same time. A running agent keeps one, and every tool call needs one more.
const GUESTS: usize = 64;
/// Shortest time between two questions of the same connection.
const PACE: Duration = Duration::from_millis(5);
/// Failed attempts to wait for a program before the door counts as broken.
const PATIENCE: u32 = 20;

/// What a program wants from the editor.
pub(super) enum Ask {
    /// The program is running.
    Attend,
    Status,
    Open,
    Tool(Box<Call>),
    /// The slow part of a tool call is over.
    Done(Option<What>, Done),
}

/// What the thread of a connection does next.
pub(super) enum Step {
    /// Send this and wait for the next question.
    Answer(Reply),
    /// Send this and hang up.
    End(Reply),
    /// Do this and report the result.
    Work(Work),
}

/// A question that waits for the editor. Dropping it without an answer hangs up.
pub(super) struct Question {
    pub door: u64,
    pub client: u64,
    pub agent: Agent,
    pub project: Uuid,
    pub ask: Ask,
    pub reply: mpsc::Sender<Step>,
}

/// An open connection for programs. Dropping it ends everything behind it.
pub(super) struct Door(Arc<Shared>);

struct Shared {
    number: u64,
    closed: AtomicBool,
    guests: AtomicUsize,
    /// Ends the wait of the listener, as soon as there is one.
    closer: Mutex<Option<Closer>>,
}

impl Shared {
    fn closed(&self) -> bool {
        self.closed.load(Ordering::SeqCst)
    }
}

impl Door {
    pub fn open(
        root: PathBuf,
        number: u64,
        post: impl Fn(Message) + Send + Clone + 'static,
    ) -> io::Result<Self> {
        let shared = Arc::new(Shared {
            number,
            closed: AtomicBool::new(false),
            guests: AtomicUsize::new(0),
            closer: Mutex::new(None),
        });
        let inside = Arc::clone(&shared);
        thread::Builder::new()
            .name("rengine-bridge".into())
            .spawn(move || {
                if listen(&root, &inside, &post).is_err() && !inside.closed() {
                    post(Message::Closed(number));
                }
            })?;
        Ok(Self(shared))
    }

    /// Close the door and wait a moment, so that no announcement of this editor stays behind.
    pub fn end(self, patience: Duration) {
        let _ = self.close().recv_timeout(patience);
    }

    /// The result arrives when nobody can find the door any more.
    fn close(&self) -> mpsc::Receiver<()> {
        let (done, wait) = mpsc::channel();
        // From here on every question gets a refusal, also on connections that are still open.
        self.0.closed.store(true, Ordering::SeqCst);
        let closer = self
            .0
            .closer
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        // A listener that is still starting looks at the mark itself.
        if let Some(closer) = closer {
            let _ = thread::Builder::new()
                .name("rengine-bridge-end".into())
                .spawn(move || {
                    closer.close();
                    let _ = done.send(());
                });
        }
        wait
    }
}

impl Drop for Door {
    fn drop(&mut self) {
        self.close();
    }
}

fn listen(
    root: &std::path::Path,
    shared: &Arc<Shared>,
    post: &(impl Fn(Message) + Send + Clone + 'static),
) -> io::Result<()> {
    let listener = Listener::open(root)?;
    *shared.closer.lock().unwrap_or_else(PoisonError::into_inner) = Some(listener.closer());
    if shared.closed() {
        return Ok(());
    }
    post(Message::Opened(shared.number));
    let mut failures = 0;
    loop {
        let guest = match listener.accept() {
            _ if shared.closed() => return Ok(()),
            Ok(guest) => guest,
            Err(error) if failures == PATIENCE => return Err(error),
            Err(_) => {
                failures += 1;
                thread::sleep(PACE);
                continue;
            }
        };
        failures = 0;
        let seat = Seat(Arc::clone(shared));
        // One more connection would not help a program that never ends its old ones.
        if shared.guests.fetch_add(1, Ordering::SeqCst) >= GUESTS {
            continue;
        }
        let mail = post.clone();
        // Without a thread the guest is sent away.
        let _ = thread::Builder::new()
            .name("rengine-bridge-guest".into())
            .spawn(move || serve(guest, &seat.0, &mail));
    }
}

/// Place of one connection. It is free again when the connection ends for any reason.
struct Seat(Arc<Shared>);

impl Drop for Seat {
    fn drop(&mut self) {
        self.0.guests.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Tells the editor that a program is gone, also when its thread failed.
struct Presence<'a, P: Fn(Message)>(u64, &'a P);

impl<P: Fn(Message)> Drop for Presence<'_, P> {
    fn drop(&mut self) {
        (self.1)(Message::Left(self.0));
    }
}

/// Questions of one connection, in order. Every one waits for the answer to the last one.
fn serve(guest: Guest, shared: &Shared, post: &impl Fn(Message)) {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    // A stranger is gone before the editor hears of it.
    let Ok((hello, link)) = guest.check() else {
        return;
    };
    let client = NEXT.fetch_add(1, Ordering::Relaxed);
    let mut presence = None;
    let ask = |ask| {
        let (reply, step) = mpsc::channel();
        post(Message::Question(Question {
            door: shared.number,
            client,
            agent: hello.agent,
            project: hello.project,
            ask,
            reply,
        }));
        step.recv().ok()
    };
    while let Ok(request) = link.next() {
        let start = Instant::now();
        let mut what = None;
        let mut step = ask(match request {
            Request::Attend(_) => {
                // Only once: a second mark would say goodbye as soon as it is dropped.
                presence.get_or_insert_with(|| Presence(client, post));
                Ask::Attend
            }
            Request::Status => Ask::Status,
            Request::Open => Ask::Open,
            Request::Tool(call) => {
                what = kind(&call);
                Ask::Tool(Box::new(call))
            }
        });
        while let Some(Step::Work(work)) = step {
            let done = work(&|| shared.closed());
            step = ask(Ask::Done(what, done));
        }
        match step {
            Some(Step::Answer(reply)) if link.answer(&reply).is_ok() => {}
            Some(Step::End(reply)) => {
                let _ = link.answer(&reply);
                return;
            }
            _ => return,
        }
        // Nobody can keep the editor busy with nothing but questions.
        thread::sleep(PACE.saturating_sub(start.elapsed()));
    }
}
