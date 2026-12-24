//! Network side of a room on a thread of its own. Strangers get little time, little memory
//! and no information, and a slow or silent visitor never delays the others.

use std::{
    collections::BTreeMap,
    io,
    net::{IpAddr, SocketAddr},
    path::Path,
    pin::pin,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    thread::JoinHandle,
    time::{Duration, Instant},
};

use rengine_collab::{
    client::{HEARTBEAT, SILENCE},
    message::{Denial, Event, Request},
    outbox::Next,
    wire::{self, Packet, Receiver, Sender, WireError, encode},
};
use tokio::{
    net::{
        TcpListener, TcpStream,
        tcp::{OwnedReadHalf, OwnedWriteHalf},
    },
    sync::{Notify, Semaphore, SemaphorePermit, watch},
    task::spawn_blocking,
    time::{sleep, timeout},
};
use uuid::Uuid;

use crate::{
    room::{Link, Room, Visitor, clock},
    store::RoomError,
};

/// Time for the encrypted handshake, and again for the first message.
const HANDSHAKE: Duration = Duration::from_secs(8);
/// Connections that have not proved a key yet.
const STRANGERS: usize = 16;
const STRANGERS_PER_ADDRESS: u32 = 6;
/// Failed attempts of one address before it has to wait.
const FAILURES: u32 = 24;
const FAILURE_PAUSE: Duration = Duration::from_secs(60);
/// Connections that can run at once, including those that are about to end.
const VISITS: usize = 64;
/// Connections that only hear that the room is busy. More of them hear nothing.
const ANSWERS: usize = 64;
/// Regular messages per second, and how many may arrive at once after an interruption.
const RATE: f32 = 120.;
const BURST: f32 = 700.;
/// Bytes that count as much as one more message.
const WEIGHT: f32 = 32_768.;
/// Time for the last messages of a connection.
const FAREWELL: Duration = Duration::from_secs(2);
const TICK: Duration = Duration::from_millis(500);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Recent behavior of an address without a known key.
#[derive(Default)]
struct Address {
    open: u32,
    failed: u32,
    last: Option<Instant>,
}

struct Shared {
    room: Mutex<Room>,
    addresses: Mutex<BTreeMap<IpAddr, Address>>,
    strangers: Semaphore,
    visits: Semaphore,
    answers: Semaphore,
    stop: Notify,
    closing: watch::Sender<bool>,
}

/// A running room. Dropping it closes the room for everyone.
pub struct Host {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<io::Result<()>>>,
    address: SocketAddr,
    id: Uuid,
    identity: [u8; 32],
}

impl Host {
    /// Open a room from its folder and listen on an address. Port zero picks a free one.
    pub fn start(folder: &Path, listen: SocketAddr) -> Result<Self, RoomError> {
        let room = Room::open(folder)?;
        let (id, identity) = (room.id(), room.identity().public);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let listener = runtime.block_on(TcpListener::bind(listen))?;
        let address = listener.local_addr()?;
        let shared = Arc::new(Shared {
            room: Mutex::new(room),
            addresses: Mutex::default(),
            strangers: Semaphore::new(STRANGERS),
            visits: Semaphore::new(VISITS),
            answers: Semaphore::new(ANSWERS),
            stop: Notify::new(),
            closing: watch::Sender::new(false),
        });
        let state = shared.clone();
        let thread = std::thread::Builder::new()
            .name("room host".into())
            .spawn(move || {
                let saved = runtime.block_on(serve(state, listener));
                runtime.shutdown_timeout(Duration::from_secs(5));
                saved
            })?;
        Ok(Self {
            shared,
            thread: Some(thread),
            address,
            id,
            identity,
        })
    }

    /// Address the room listens on.
    pub fn address(&self) -> SocketAddr {
        self.address
    }
    /// Identity of the room.
    pub fn room(&self) -> Uuid {
        self.id
    }
    /// Public key for the links of this room.
    pub fn identity(&self) -> [u8; 32] {
        self.identity
    }

    /// Say goodbye to everyone and save. This takes a few seconds when someone does not
    /// answer. After an error the edits are still in the journal, and the room opens again.
    pub fn close(mut self) -> Result<(), RoomError> {
        self.end()
    }

    fn end(&mut self) -> Result<(), RoomError> {
        self.shared.stop.notify_one();
        let Some(thread) = self.thread.take() else {
            return Ok(());
        };
        let saved = thread.join();
        Ok(saved.unwrap_or_else(|_| Err(io::Error::other("The room stopped unexpectedly.")))?)
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        let _ = self.end();
    }
}

async fn serve(shared: Arc<Shared>, listener: TcpListener) -> io::Result<()> {
    let state = shared.clone();
    // The listener moves in here, so the port is free as soon as nobody else may come.
    let accept = async move {
        loop {
            match listener.accept().await {
                Ok((stream, from)) => {
                    let shared = state.clone();
                    tokio::spawn(async move { knock(&shared, stream, from.ip()).await });
                }
                // Too many open files or a connection that ended early.
                Err(_) => sleep(Duration::from_millis(100)).await,
            }
        }
    };
    tokio::select! {
        () = accept => {}
        () = work(&shared) => {}
    }
    shared.closing.send_replace(true);
    let saved = lock(&shared.room).close();
    // Everybody hears why the room ends.
    let _ = timeout(FAREWELL, shared.visits.acquire_many(VISITS as u32)).await;
    saved
}

/// Regular work until the room has to end. A save that runs already finishes first.
async fn work(shared: &Shared) {
    loop {
        tokio::select! {
            () = sleep(TICK) => {}
            () = shared.stop.notified() => return,
        }
        let due = lock(&shared.room).tick(Instant::now());
        if let Some(work) = due {
            let done = spawn_blocking(|| work.run()).await.unwrap_or_default();
            lock(&shared.room).done(&done);
        }
        lock(&shared.addresses).retain(|_, address| {
            address.open > 0 || address.last.is_some_and(|at| at.elapsed() < FAILURE_PAUSE)
        });
    }
}

/// Wait until the room ends for everyone.
async fn closing(shared: &Shared) {
    let mut closing = shared.closing.subscribe();
    let _ = closing.wait_for(|closing| *closing).await;
}

/// Connection without a known person. It counts as a failed attempt until someone comes in.
struct Stranger<'a> {
    shared: &'a Shared,
    from: IpAddr,
    failed: bool,
    _place: SemaphorePermit<'a>,
}

impl<'a> Stranger<'a> {
    fn admit(shared: &'a Shared, from: IpAddr) -> Option<Self> {
        let place = shared.strangers.try_acquire().ok()?;
        let mut addresses = lock(&shared.addresses);
        let address = addresses.entry(from).or_default();
        if address.last.is_some_and(|at| at.elapsed() >= FAILURE_PAUSE) {
            address.failed = 0;
        }
        if address.open >= STRANGERS_PER_ADDRESS || address.failed >= FAILURES {
            return None;
        }
        address.open += 1;
        Some(Self {
            shared,
            from,
            failed: true,
            _place: place,
        })
    }
}

impl Drop for Stranger<'_> {
    fn drop(&mut self) {
        let mut addresses = lock(&self.shared.addresses);
        let address = addresses.entry(self.from).or_default();
        address.open = address.open.saturating_sub(1);
        if self.failed {
            address.failed += 1;
            address.last = Some(Instant::now());
        }
    }
}

/// Decide whether an unknown address gets any attention.
async fn knock(shared: &Shared, mut stream: TcpStream, from: IpAddr) {
    let _ = stream.set_nodelay(true);
    let place = shared.visits.try_acquire().ok();
    let stranger = place.as_ref().and_then(|_| Stranger::admit(shared, from));
    let Some(stranger) = stranger else {
        drop(place);
        if let Ok(_answer) = shared.answers.try_acquire() {
            let _ = timeout(FAREWELL, wire::busy(&mut stream)).await;
        }
        return;
    };
    let visit = tokio::select! {
        visit = greet(shared, stream, stranger) => visit,
        () = closing(shared) => None,
    };
    if let Some(visit) = visit {
        talk(shared, visit).await;
    }
}

/// Connection of someone who may be here.
struct Visit {
    me: Visitor,
    link: Arc<Link>,
    receiver: Receiver<OwnedReadHalf>,
    sender: Sender<OwnedWriteHalf>,
}

/// Check the key and the first message of a stranger.
async fn greet(
    shared: &Shared,
    mut stream: TcpStream,
    mut stranger: Stranger<'_>,
) -> Option<Visit> {
    let identity = lock(&shared.room).identity().clone();
    let secret = async |id: [u8; 16]| lock(&shared.room).secret(&id);
    let shake = wire::accept(&mut stream, &identity, secret);
    let (sealed, key) = timeout(HANDSHAKE, shake).await.ok()?.ok()?;
    let link = Arc::new(Link::default());
    let (read, write) = stream.into_split();
    let mut receiver = Receiver::new(read, sealed.clone(), link.limit.clone());
    let mut sender = Sender::new(write, sealed);
    let first = match timeout(HANDSHAKE, receiver.next()).await.ok()? {
        Ok(Packet::Message(data)) => serde_json::from_slice(&data).ok(),
        Ok(Packet::File { .. }) | Err(WireError::TooLarge) => None,
        Err(_) => return None,
    };
    let entered = match first {
        Some(Request::Hello(hello)) => {
            let now = Instant::now();
            lock(&shared.room).enter(&key, &hello, link.clone(), now, clock())
        }
        _ => Err(Denial::Rejected),
    };
    let why = match entered {
        Ok(me) => {
            stranger.failed = false;
            return Some(Visit {
                me,
                link,
                receiver,
                sender,
            });
        }
        Err(why) => why,
    };
    // Someone who only came at a bad time may try again.
    stranger.failed = !matches!(why, Denial::Full | Denial::Closed);
    drop(stranger);
    let goodbye = async {
        if let Some(data) = encode(&Event::Denied(why))
            && sender.message(&data).await.is_ok()
        {
            sender.close().await;
            drain(&mut receiver).await;
        }
    };
    let _ = timeout(FAREWELL, goodbye).await;
    None
}

/// Read without listening. Closing a connection with unread data would discard the last
/// message on its way.
async fn drain(receiver: &mut Receiver<OwnedReadHalf>) {
    while matches!(receiver.next().await, Ok(_) | Err(WireError::TooLarge)) {}
}

/// Allowance that refills over time. Using too much of it slows the sender down, but
/// nothing gets lost.
struct Budget {
    left: f32,
    at: Instant,
}

impl Budget {
    /// Pay for a message that was handled already.
    async fn spend(&mut self, bytes: usize) {
        let now = Instant::now();
        let earned = now.duration_since(self.at).as_secs_f32() * RATE;
        self.left = (self.left + earned).min(BURST) - 1. - bytes as f32 / WEIGHT;
        self.at = now;
        if self.left < 0. {
            sleep(Duration::from_secs_f32(-self.left / RATE)).await;
        }
    }
}

/// Carry messages both ways until one side ends.
async fn talk(shared: &Shared, visit: Visit) {
    let Visit {
        me,
        link,
        mut receiver,
        mut sender,
    } = visit;
    receiver.silence = SILENCE;
    let leave = || lock(&shared.room).leave(me);
    let listen = async {
        let mut budget = Budget {
            left: BURST,
            at: Instant::now(),
        };
        loop {
            let result = match receiver.next().await {
                Ok(Packet::Message(data)) => {
                    let request = serde_json::from_slice(&data);
                    let result = match request {
                        Ok(request) => lock(&shared.room).message(me, request, Instant::now()),
                        Err(_) => Err(Denial::Rejected),
                    };
                    result.map(|()| Some(data.len()))
                }
                Ok(Packet::File {
                    digest,
                    offset,
                    data,
                }) => {
                    let asked = lock(&shared.room).part(me, &digest, offset, &data);
                    // The room asks for every part, so these need no other limit.
                    Ok((!asked).then_some(data.len()))
                }
                Err(WireError::TooLarge) => Err(Denial::Rejected),
                Err(_) => return,
            };
            match result {
                Ok(None) => {}
                Ok(Some(bytes)) => budget.spend(bytes).await,
                Err(why) => {
                    link.deny(why);
                    leave();
                    return drain(&mut receiver).await;
                }
            }
        }
    };
    let speak = async {
        let alive = Arc::new(encode(&Event::Pong(0)).unwrap_or_default());
        loop {
            let next = tokio::select! {
                next = link.outbox.next() => next,
                () = sleep(HEARTBEAT) => Next::Message(alive.clone()),
            };
            let sent = match next {
                Next::Message(data) => sender.message(&data).await,
                Next::File(digest, offset) => {
                    let data = lock(&shared.room).read(me, &digest, offset);
                    match data {
                        Some(data) => sender.file(&digest, offset, &data).await,
                        None => Ok(()),
                    }
                }
                Next::Closed => return sender.close().await,
            };
            if sent.is_err() {
                return;
            }
        }
    };
    let late = async {
        link.over.notified().await;
        sleep(FAREWELL).await;
    };
    let (mut listen, mut speak) = (pin!(listen), pin!(speak));
    tokio::select! {
        () = &mut speak => {
            leave();
            let _ = timeout(FAREWELL, &mut listen).await;
        }
        () = &mut listen => {
            leave();
            let _ = timeout(FAREWELL, &mut speak).await;
        }
        // The rest would only wait in memory, or for someone who does not read it.
        () = link.cut.notified() => leave(),
        () = late => leave(),
    }
}
