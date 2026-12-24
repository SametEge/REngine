//! Connection to a room on a thread of its own. The editor only exchanges messages with it
//! and never waits for the network, a disk or an address lookup.

use std::{
    collections::BTreeMap,
    io,
    net::SocketAddr,
    path::PathBuf,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

use tokio::{
    net::{TcpStream, lookup_host},
    sync::{Notify, mpsc},
    time::{sleep, timeout},
};

use crate::{
    depot::{Depot, DepotError},
    gate::Gate,
    link::Address,
    message::{
        Checksum, Denial, Event, FILE_WINDOW, FileInfo, Key, MAX_MESSAGE, Presence, Request,
    },
    outbox::{Next, Outbox},
    wire::{self, Packet, Receiver, Sealed, Sender, WireError, encode},
};

/// Time to find the addresses of a name.
const LOOKUP_TIME: Duration = Duration::from_secs(5);
/// Time for one address. A name can have an old one that never answers.
const CONNECT_TIME: Duration = Duration::from_secs(3);
/// Addresses tried for one name.
const MAX_ADDRESSES: usize = 4;
const HANDSHAKE_TIME: Duration = Duration::from_secs(8);
/// Pause between two signs of life.
pub const HEARTBEAT: Duration = Duration::from_secs(4);
/// Silence that counts as a lost connection.
pub const SILENCE: Duration = Duration::from_secs(16);
const LONGEST_PAUSE: Duration = Duration::from_secs(12);
/// Time for the last messages after leaving.
const FAREWELL: Duration = Duration::from_millis(800);
/// Time to read why the room ended the connection.
const LAST_WORDS: Duration = Duration::from_millis(500);
/// Downloads at the same time. The others wait, so a slow connection finishes the first
/// files early instead of all of them late.
const DOWNLOADS: usize = 4;
/// Longest time for the news of one frame. An edit in a large project takes a while, and
/// somebody can send edits faster than an editor applies them.
const LISTEN: Duration = Duration::from_millis(8);

/// Where to connect, and with which keys. The first known key wins.
#[derive(Clone, Debug)]
pub struct Visit {
    /// Room.
    pub address: Address,
    /// Own key of an earlier visit, followed by the invitation.
    pub keys: Vec<Key>,
    /// This person was in the room before. A full room, or another room at the same
    /// address, is then only a reason to wait.
    pub known: bool,
}

/// Why the connection will not come back by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// The room said so.
    Denied(Denial),
    /// The room is not usable from here.
    Wire(WireError),
}

/// News from the connection.
#[derive(Clone, Debug, PartialEq)]
pub enum Signal {
    /// The encrypted connection stands. The room waits for a hello.
    Open {
        /// Key that the room accepted.
        key: [u8; 16],
    },
    /// Message from the room.
    Message(Event),
    /// The connection broke. The next attempt follows by itself.
    Lost(WireError),
    /// A shared file is complete and verified.
    File(Checksum),
    /// A shared file cannot be stored on this computer, or the room no longer has it.
    FileFailed(Checksum, DepotError),
    /// No further attempt.
    Ended(End),
}

/// News together with the queue of a new connection.
type Letter = (Signal, Option<Arc<Outbox>>);

/// Bytes of the files on their way.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Transfer {
    /// Bytes that arrived.
    pub done: u64,
    /// Bytes of all wanted files.
    pub total: u64,
    /// Wanted files.
    pub files: usize,
}

impl Transfer {
    /// Share between zero and one hundred.
    pub fn percent(&self) -> u8 {
        (self.done.min(self.total) * 100)
            .checked_div(self.total)
            .unwrap_or(0) as u8
    }
    fn add(self, done: u64, size: u64) -> Self {
        Self {
            done: self.done + done,
            total: self.total.saturating_add(size),
            files: self.files + 1,
        }
    }
}

/// Content that this computer can send.
struct Offer {
    /// Everything in the project with this content, and whether the room heard about it on
    /// the present connection.
    names: Vec<(FileInfo, bool)>,
    data: Arc<Vec<u8>>,
    /// Bytes that the room already has.
    sent: u64,
}

/// Content that this computer needs.
struct Want {
    info: FileInfo,
    /// Bytes that arrived.
    done: u64,
}

#[derive(Default)]
struct Files {
    offered: BTreeMap<Checksum, Offer>,
    wanted: BTreeMap<Checksum, Want>,
}

impl Files {
    /// Another connection, or a new permission, has to hear about all files again.
    fn forget(&mut self) {
        let names = self.offered.values_mut().flat_map(|offer| &mut offer.names);
        names.for_each(|(_, told)| *told = false);
    }
}

#[derive(Default)]
struct Shared {
    /// Queue of the newest connection, which the editor may not know about yet.
    outbox: Mutex<Arc<Outbox>>,
    files: Mutex<Files>,
    /// The list of files changed.
    fresh: Notify,
    /// Ends a pause between attempts.
    hurry: Notify,
    stop: AtomicBool,
    /// Wakes the connection after a change of `stop`.
    halt: Notify,
    latency: AtomicU64,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Shared {
    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Acquire)
    }
    async fn halted(&self) {
        while !self.stopped() {
            self.halt.notified().await;
        }
    }
}

/// Handle of a running connection. Dropping it ends the connection.
pub struct Client {
    shared: Arc<Shared>,
    signals: mpsc::Receiver<Letter>,
    /// Queue of the connection that the caller heard about. Nothing goes to a newer one
    /// before its hello, and what was meant for an older one is lost with it.
    bound: Option<Arc<Outbox>>,
    /// When the present frame began to listen.
    since: Option<Instant>,
    thread: Option<JoinHandle<()>>,
}

impl Client {
    /// Connect in the background and stay connected. Finished downloads go to `folder`.
    pub fn start(visit: Visit, folder: PathBuf) -> io::Result<Self> {
        let depot = Depot::open(folder)?;
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let shared = Arc::new(Shared::default());
        // The network waits when the editor is busy, instead of filling the memory.
        let (tx, signals) = mpsc::channel(1024);
        let worker = Worker {
            shared: shared.clone(),
            signals: tx,
            depot,
            gate: Gate::default(),
            windows: BTreeMap::new(),
            live: false,
            known: visit.known,
            closed: false,
        };
        let thread = std::thread::Builder::new()
            .name("room client".into())
            .spawn(move || {
                runtime.block_on(worker.run(visit));
                // An address lookup can take long and must not delay the editor.
                runtime.shutdown_background();
            })?;
        Ok(Self {
            shared,
            signals,
            bound: None,
            since: None,
            thread: Some(thread),
        })
    }

    /// Next news, if any. From [`Signal::Open`] on, messages go to that connection.
    ///
    /// Every frame calls this until it returns None. A room that never stops talking gets a
    /// short time, and what is left waits for the next frame.
    pub fn poll(&mut self) -> Option<Signal> {
        let since = *self.since.get_or_insert_with(Instant::now);
        let next = if since.elapsed() < LISTEN {
            self.signals.try_recv().ok()
        } else {
            None
        };
        let Some((signal, outbox)) = next else {
            self.since = None;
            return None;
        };
        if let Signal::Open { .. } | Signal::Lost(_) | Signal::Ended(_) = signal {
            self.bound = outbox;
        }
        Some(signal)
    }

    /// Send a message on the present connection. It is lost together with the connection.
    pub fn send(&self, request: &Request) {
        if self.bound.is_some()
            && let Some(data) = encode(request)
        {
            self.push(data);
        }
    }

    /// Send a message that is encoded already.
    pub(crate) fn push(&self, data: Vec<u8>) {
        if let Some(outbox) = &self.bound {
            outbox.push(Arc::new(data));
        }
    }

    /// Replace the own picture at the others.
    pub fn present(&self, presence: Presence) {
        if let Some(outbox) = &self.bound
            && let Some(data) = encode(&Request::Presence(presence))
        {
            outbox.replace(uuid::Uuid::nil(), Arc::new(data));
        }
    }

    /// Offer a file from this computer to the room, now or as soon as it is there.
    pub fn provide(&self, info: FileInfo, data: Arc<Vec<u8>>) {
        let mut files = lock(&self.shared.files);
        let offer = files.offered.entry(info.digest).or_insert_with(|| Offer {
            names: vec![],
            data: data.clone(),
            sent: 0,
        });
        offer.data = data;
        if !offer.names.iter().any(|(known, _)| *known == info) {
            offer.names.retain(|(known, _)| known.id != info.id);
            offer.names.push((info, false));
        }
        drop(files);
        self.shared.fresh.notify_one();
    }

    /// The room has the file or does not want it, so this computer no longer needs to keep
    /// it ready.
    pub fn delivered(&self, info: &FileInfo) {
        let mut files = lock(&self.shared.files);
        if let Some(offer) = files.offered.get_mut(&info.digest) {
            offer.names.retain(|(known, _)| known.id != info.id);
            if offer.names.is_empty() {
                files.offered.remove(&info.digest);
            }
        }
    }

    /// Offer all files once more, because the room did not listen before.
    pub fn repeat_offers(&self) {
        lock(&self.shared.files).forget();
        self.shared.fresh.notify_one();
    }

    /// Download a file that the room has, now or as soon as the room is there.
    pub fn fetch(&self, info: FileInfo) {
        let mut files = lock(&self.shared.files);
        let wanted = files.wanted.entry(info.digest);
        wanted.or_insert(Want { info, done: 0 });
        drop(files);
        // The worker opens the file, so a slow disk never stops the editor.
        self.shared.fresh.notify_one();
    }

    /// Progress of all downloads.
    pub fn downloads(&self) -> Transfer {
        let files = lock(&self.shared.files);
        let wanted = files.wanted.values();
        wanted.fold(Transfer::default(), |sum, want| {
            sum.add(want.done, want.info.size)
        })
    }

    /// Progress of all uploads.
    pub fn uploads(&self) -> Transfer {
        let files = lock(&self.shared.files);
        let offered = files.offered.values();
        offered.fold(Transfer::default(), |sum, offer| {
            let size = offer.names.first().map_or(0, |(info, _)| info.size);
            sum.add(offer.sent, size)
        })
    }

    /// Time of the last round trip.
    pub fn latency(&self) -> Option<Duration> {
        let micros = self.shared.latency.load(Ordering::Relaxed);
        (micros > 0).then(|| Duration::from_micros(micros))
    }

    /// Try again now instead of at the end of the pause.
    pub fn hurry(&self) {
        self.shared.hurry.notify_one();
    }

    /// Drop the connection and start a new one, because the copy no longer fits.
    pub fn again(&self) {
        if let Some(outbox) = &self.bound {
            outbox.close();
        }
    }

    /// End the connection without waiting for it.
    pub fn stop(&self) {
        self.end();
    }

    /// Send the last messages and wait shortly for them to arrive.
    pub fn finish(mut self) {
        self.send(&Request::Leave);
        self.end();
        // Nobody reads the news anymore, so the connection must not wait for that.
        self.signals.close();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }

    fn end(&self) {
        self.shared.stop.store(true, Ordering::Release);
        if let Some(outbox) = &self.bound {
            outbox.close();
        }
        lock(&self.shared.outbox).close();
        self.shared.hurry.notify_one();
        self.shared.halt.notify_one();
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        self.end();
    }
}

struct Worker {
    shared: Arc<Shared>,
    signals: mpsc::Sender<Letter>,
    depot: Depot,
    gate: Gate,
    /// End of the requested window of each running download.
    windows: BTreeMap<Checksum, u64>,
    /// The room sent everything this person missed, so files can follow.
    live: bool,
    /// This person was in the room, now or earlier.
    known: bool,
    /// The owner closed the room and did not open it again yet.
    closed: bool,
}

/// Outcome of one connection.
enum Close {
    Lost(WireError),
    Denied(Denial),
    /// The editor ended it.
    Done,
}

/// Encrypted connection, and the key that the room accepted.
type Open = (TcpStream, Sealed, [u8; 16]);

/// No address let this person in.
struct Miss {
    why: WireError,
    /// Another attempt would end in the same way.
    last: bool,
}

impl Worker {
    async fn run(mut self, visit: Visit) {
        self.depot.tidy();
        let mut pause = Duration::ZERO;
        while !self.shared.stopped() {
            if !pause.is_zero() {
                // A random share keeps many people from returning in the same moment.
                let mut random = [0];
                let _ = getrandom::fill(&mut random);
                let wait = pause.mul_f32(0.7 + f32::from(random[0]) / 850.);
                let _ = timeout(wait, self.shared.hurry.notified()).await;
            }
            pause = (pause * 2).clamp(Duration::from_millis(400), LONGEST_PAUSE);
            self.attention().await;
            let reached = tokio::select! {
                // The first look at an attempt can already open a connection, and nobody
                // may knock after the end.
                biased;
                () = self.shared.halted() => return,
                reached = self.reach(&visit) => reached,
            };
            let lost = match reached {
                Ok((stream, sealed, key)) => {
                    let outbox = Arc::new(Outbox::default());
                    *lock(&self.shared.outbox) = outbox.clone();
                    let open = (Signal::Open { key }, Some(outbox.clone()));
                    if self.shared.stopped() || self.signals.send(open).await.is_err() {
                        return;
                    }
                    let began = Instant::now();
                    let close = self.serve(stream, sealed, &outbox).await;
                    outbox.close();
                    self.rest();
                    if began.elapsed() > Duration::from_secs(20) {
                        pause = Duration::from_millis(200);
                    }
                    match close {
                        Close::Done => continue,
                        Close::Lost(error) => error,
                        Close::Denied(Denial::Slow) => WireError::Closed,
                        Close::Denied(Denial::Closed) => WireError::RoomClosed,
                        Close::Denied(Denial::Full) if self.known => WireError::Busy,
                        Close::Denied(why) => {
                            self.tell(Signal::Ended(End::Denied(why))).await;
                            return;
                        }
                    }
                }
                // Someone who was in the room only finds another one at its address.
                Err(miss) if miss.last && !(self.known && miss.why == WireError::UnknownKey) => {
                    self.tell(Signal::Ended(End::Wire(miss.why))).await;
                    return;
                }
                Err(miss) => miss.why,
            };
            let lost = match lost {
                // The reason stays the same until something answers for the room again.
                WireError::Closed | WireError::UnknownKey if self.closed => WireError::RoomClosed,
                lost => lost,
            };
            self.closed = lost == WireError::RoomClosed;
            self.tell(Signal::Lost(lost)).await;
        }
    }

    /// Report to the editor. It may be gone, and then the connection only ends properly.
    async fn tell(&self, signal: Signal) {
        let _ = self.signals.send((signal, None)).await;
    }

    /// Wait until the editor has heard everything. One that stands still for long would
    /// miss the time that the room gives a new connection, again and again.
    async fn attention(&self) {
        while self.signals.capacity() < self.signals.max_capacity()
            && !self.signals.is_closed()
            && !self.shared.stopped()
        {
            sleep(Duration::from_millis(20)).await;
        }
    }

    /// Nothing of a connection outlasts it, except the bytes of unfinished files.
    fn rest(&mut self) {
        self.live = false;
        self.windows.clear();
        self.depot.pause();
        lock(&self.shared.files).forget();
        self.shared.latency.store(0, Ordering::Relaxed);
    }

    /// Try every address with every key.
    async fn reach(&self, visit: &Visit) -> Result<Open, Miss> {
        // Answers that will stay the same, and reasons that can pass.
        let (mut last, mut passing) = (None, None);
        for host in &visit.address.hosts {
            let target = (host.as_str(), visit.address.port);
            let found = match timeout(LOOKUP_TIME, lookup_host(target)).await {
                Ok(Ok(found)) => found.take(MAX_ADDRESSES).collect(),
                _ => vec![],
            };
            if found.is_empty() {
                passing = passing.or(Some(WireError::Closed));
            }
            for address in found {
                match self.knock(address, visit).await {
                    Ok(open) => return Ok(open),
                    // Another room can use one of the addresses. Only when nobody else is
                    // left, the answer is about this room.
                    Err(error @ (WireError::Version(_) | WireError::UnknownKey)) => {
                        if !matches!(last, Some(WireError::Version(_))) {
                            last = Some(error);
                        }
                    }
                    // A busy room says more than an address without an answer.
                    Err(error) if passing.is_none_or(|old| old == WireError::Closed) => {
                        passing = Some(error);
                    }
                    Err(_) => {}
                }
            }
        }
        Err(Miss {
            why: last.or(passing).unwrap_or(WireError::Closed),
            last: last.is_some() && passing.is_none(),
        })
    }

    /// Try one address with every key.
    async fn knock(&self, address: SocketAddr, visit: &Visit) -> Result<Open, WireError> {
        let mut answer = WireError::Closed;
        for key in &visit.keys {
            let connect = timeout(CONNECT_TIME, TcpStream::connect(address)).await;
            let mut stream = connect.map_err(|_| WireError::Closed)??;
            let _ = stream.set_nodelay(true);
            let shake = wire::connect(&mut stream, &visit.address.identity, key);
            answer = match timeout(HANDSHAKE_TIME, shake).await {
                Ok(Ok(sealed)) => return Ok((stream, sealed, key.id)),
                Ok(Err(error)) => error,
                Err(_) => WireError::Closed,
            };
            if answer != WireError::UnknownKey {
                break;
            }
        }
        Err(answer)
    }

    async fn serve(&mut self, stream: TcpStream, sealed: Sealed, outbox: &Outbox) -> Close {
        let (read, write) = stream.into_split();
        let limit = Arc::new(AtomicUsize::new(MAX_MESSAGE));
        let mut receiver = Receiver::new(read, sealed.clone(), limit);
        receiver.silence = SILENCE;
        let mut sender = Sender::new(write, sealed);
        let shared = self.shared.clone();
        let began = Instant::now();
        // Both directions share this task, so the first one to end stops the other.
        let send = async {
            // The pause does not start again with every message. Someone who moves around
            // all the time also needs the answers to know that the room is there.
            let first = tokio::time::Instant::now() + HEARTBEAT;
            let mut beat = tokio::time::interval_at(first, HEARTBEAT);
            beat.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            // The room expects a hello before anything else, and a busy editor says it late.
            let mut greeted = false;
            loop {
                let next = tokio::select! {
                    next = outbox.next() => next,
                    _ = beat.tick(), if greeted => {
                        let sign = Request::Ping(began.elapsed().as_micros() as u64);
                        match encode(&sign) {
                            Some(data) => Next::Message(Arc::new(data)),
                            None => continue,
                        }
                    }
                };
                let sent = match next {
                    Next::Message(data) => {
                        greeted = true;
                        sender.message(&data).await
                    }
                    Next::File(digest, offset) => {
                        let data = lock(&shared.files)
                            .offered
                            .get(&digest)
                            .map(|offer| offer.data.clone());
                        let Some(data) = data else { continue };
                        let start = (offset as usize).min(data.len());
                        let end = (start + FILE_WINDOW as usize).min(data.len());
                        let sent = sender.file(&digest, offset, &data[start..end]).await;
                        if let Some(offer) = lock(&shared.files).offered.get_mut(&digest) {
                            offer.sent = end as u64;
                        }
                        sent
                    }
                    Next::Closed => {
                        sender.close().await;
                        if shared.stopped() {
                            // The room ends the connection after the last message. Ending it
                            // here, with unread data, would discard what is on its way.
                            sleep(FAREWELL).await;
                        }
                        return Close::Done;
                    }
                };
                if let Err(error) = sent {
                    return Close::Lost(error);
                }
            }
        };
        let receive = async {
            let (packets, mut arrived) = mpsc::channel(8);
            let read = async {
                loop {
                    let packet = receiver.next().await;
                    let failed = packet.is_err();
                    if packets.send(packet).await.is_err() || failed {
                        // Wait for the other half, which reports the error.
                        std::future::pending::<()>().await;
                    }
                }
            };
            let handle = async {
                loop {
                    let packet = tokio::select! {
                        () = shared.fresh.notified() => {
                            self.fill(outbox).await;
                            continue;
                        }
                        packet = arrived.recv() => packet,
                    };
                    let close = match packet {
                        Some(Ok(Packet::Message(data))) => self.message(&data, outbox, began).await,
                        Some(Ok(Packet::File {
                            digest,
                            offset,
                            data,
                        })) => {
                            self.part(digest, offset, &data, outbox).await;
                            None
                        }
                        Some(Err(error)) => Some(Close::Lost(error)),
                        None => Some(Close::Lost(WireError::Closed)),
                    };
                    if let Some(close) = close {
                        return close;
                    }
                }
            };
            tokio::select! {
                close = handle => close,
                () = read => Close::Done,
            }
        };
        let stop = async {
            shared.halted().await;
            sleep(FAREWELL).await;
        };
        let mut receive = std::pin::pin!(receive);
        tokio::select! {
            close = send => match close {
                // The room may have said why before the connection broke.
                Close::Lost(error) => timeout(LAST_WORDS, &mut receive)
                    .await
                    .unwrap_or(Close::Lost(error)),
                close => close,
            },
            close = &mut receive => close,
            () = stop => Close::Done,
        }
    }

    async fn message(&mut self, data: &[u8], outbox: &Outbox, began: Instant) -> Option<Close> {
        let event = serde_json::from_slice(data).ok();
        let Some(event) = event.and_then(|event| self.gate.pass(event)) else {
            return Some(Close::Lost(WireError::Invalid));
        };
        match event {
            Event::Denied(why) => return Some(Close::Denied(why)),
            Event::Pong(sent) => {
                if sent > 0 {
                    let trip = (began.elapsed().as_micros() as u64).saturating_sub(sent);
                    self.shared.latency.store(trip.max(1), Ordering::Relaxed);
                }
            }
            Event::Want { digest, offset } => outbox.file(digest, offset),
            Event::Missing(digest) => {
                if lock(&self.shared.files).wanted.contains_key(&digest) {
                    self.depot.release(&digest);
                    self.failed(digest, DepotError::Missing).await;
                    self.fill(outbox).await;
                }
            }
            Event::Live { .. } => {
                self.live = true;
                self.tell(Signal::Message(event)).await;
                // Continue the files of an earlier connection.
                self.fill(outbox).await;
            }
            event => {
                if let Event::Welcome(_) = event {
                    (self.known, self.closed) = (true, false);
                }
                self.tell(Signal::Message(event)).await;
            }
        }
        None
    }

    /// Offer files that the room did not hear about, and start as many downloads as may run
    /// at once. Nothing happens before the room listens.
    async fn fill(&mut self, outbox: &Outbox) {
        if !self.live || self.shared.stopped() {
            return;
        }
        let mut wanted = vec![];
        {
            let mut files = lock(&self.shared.files);
            let names = files
                .offered
                .values_mut()
                .flat_map(|offer| &mut offer.names);
            for (info, told) in names {
                if !std::mem::replace(told, true)
                    && let Some(data) = encode(&Request::Offer(*info))
                {
                    outbox.push(Arc::new(data));
                }
            }
            let waiting = files.wanted.values().map(|want| want.info);
            wanted.extend(waiting.filter(|info| !self.windows.contains_key(&info.digest)));
        }
        // Small files first, so most of a scene is complete early.
        wanted.sort_by_key(|info| info.size);
        for info in wanted {
            if self.windows.len() >= DOWNLOADS {
                break;
            }
            self.open(info, outbox).await;
        }
    }

    async fn failed(&mut self, digest: Checksum, error: DepotError) {
        self.windows.remove(&digest);
        lock(&self.shared.files).wanted.remove(&digest);
        self.tell(Signal::FileFailed(digest, error)).await;
    }

    async fn finished(&mut self, digest: Checksum) {
        self.windows.remove(&digest);
        lock(&self.shared.files).wanted.remove(&digest);
        self.tell(Signal::File(digest)).await;
    }

    fn arrived(&self, digest: &Checksum, have: u64) {
        if let Some(want) = lock(&self.shared.files).wanted.get_mut(digest) {
            want.done = have;
        }
    }

    fn ask(&mut self, digest: Checksum, offset: u64, outbox: &Outbox) {
        self.windows.insert(digest, offset + FILE_WINDOW);
        if let Some(data) = encode(&Request::Fetch { digest, offset }) {
            outbox.push(Arc::new(data));
        }
    }

    /// Start or continue a download that is not running.
    async fn open(&mut self, info: FileInfo, outbox: &Outbox) {
        let digest = info.digest;
        if self.depot.has(&digest) {
            return self.finished(digest).await;
        }
        if !self.gate.store(&info) {
            return self.failed(digest, DepotError::Limit).await;
        }
        match self.depot.begin(digest, info.size) {
            Ok(offset) => {
                self.arrived(&digest, offset);
                self.ask(digest, offset, outbox);
            }
            Err(error) => self.failed(digest, error).await,
        }
    }

    async fn part(&mut self, digest: Checksum, offset: u64, data: &[u8], outbox: &Outbox) {
        if self.shared.stopped() {
            // Another visit may continue with the same folder already.
            return;
        }
        match self.depot.write(&digest, offset, data) {
            Ok(true) => self.finished(digest).await,
            Ok(false) => {
                let have = offset + data.len() as u64;
                self.arrived(&digest, have);
                // The room answers one request with one window, wherever the window starts.
                if self.windows.get(&digest).is_some_and(|end| have >= *end) {
                    self.ask(digest, have, outbox);
                }
                return;
            }
            Err(DepotError::Order) => return,
            Err(error) => self.failed(digest, error).await,
        }
        // One of the waiting files can start now.
        self.fill(outbox).await;
    }
}
