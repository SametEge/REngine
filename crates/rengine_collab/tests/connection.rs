//! One person's connection to a room that does exactly what a test tells it. The encryption
//! and the network are real, but everything stays on 127.0.0.1.

use std::{
    collections::{BTreeMap, BTreeSet},
    error::Error,
    fs,
    net::Ipv4Addr,
    path::Path,
    rc::Rc,
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use rengine_collab::{
    change::{Change, Edit, Refusal, apply, diff, digest},
    client::{Client, End, HEARTBEAT, Signal, Transfer, Visit},
    depot::{DepotError, hex},
    link::{Address, Invite},
    message::{
        Activity, AiStage, Checksum, Commit, Denial, Event, FILE_WINDOW, FileInfo, FileKind, Hello,
        Invitation, Key, MAX_FILE, MAX_FILE_COUNT, MAX_FILES, MAX_HELD, MAX_INVITES, MAX_MESSAGE,
        MAX_PEOPLE, MAX_PREVIEW, Person, Presence, Request, Role, Welcome,
    },
    seat::{Blocked, News, Phase, Seat, Ticket},
    wire::{self, Identity, Packet, Receiver, Sender, WireError, encode},
};
use rengine_core::{EntityUid, ProjectSnapshot, SceneEntity, SceneOp, Shape, Transform};
use sha2::{Digest, Sha256};
use tempfile::tempdir;
use tokio::{
    net::{
        TcpListener, TcpStream,
        tcp::{OwnedReadHalf, OwnedWriteHalf},
    },
    runtime::Runtime,
    sync::mpsc::{UnboundedReceiver, unbounded_channel},
    time::timeout,
};
use uuid::Uuid;

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

/// Longest wait for anything in these tests.
const PATIENCE: Duration = Duration::from_secs(20);
/// Long enough for a message that should not have been sent.
const MOMENT: Duration = Duration::from_millis(150);
const RED: [f32; 3] = [1., 0., 0.];
const BLUE: [f32; 3] = [0., 0., 1.];

/// The content of the expected variant, or an error that shows what came instead.
macro_rules! take {
    ($value:expr, $pattern:pat => $out:expr) => {
        match $value {
            $pattern => $out,
            other => return Err(format!("unexpected {other:?}").into()),
        }
    };
}

/// A room without rules of its own.
struct Room {
    runtime: Rc<Runtime>,
    listener: Option<TcpListener>,
    port: u16,
    identity: Identity,
    key: Key,
}

type Ends = (Receiver<OwnedReadHalf>, Sender<OwnedWriteHalf>);

impl Room {
    fn open() -> Outcome<Self> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let mut room = Self {
            runtime: Rc::new(runtime),
            listener: None,
            port: 0,
            identity: Identity::generate().ok_or("random")?,
            key: Key::generate().ok_or("random")?,
        };
        room.reopen()?;
        Ok(room)
    }

    /// Listen, on the same port as before.
    fn reopen(&mut self) -> Outcome {
        let address = (Ipv4Addr::LOCALHOST, self.port);
        let listener = self.runtime.block_on(TcpListener::bind(address))?;
        self.port = listener.local_addr()?.port();
        self.listener = Some(listener);
        Ok(())
    }

    fn close(&mut self) {
        self.listener = None;
    }

    fn address(&self) -> Address {
        Address {
            room: Uuid::nil(),
            identity: self.identity.public,
            hosts: vec!["127.0.0.1".into()],
            port: self.port,
        }
    }

    fn visit(&self, known: bool) -> Visit {
        Visit {
            address: self.address(),
            keys: vec![self.key.clone()],
            known,
        }
    }

    fn ticket(&self) -> Outcome<Ticket> {
        let invite = Invite {
            address: self.address(),
            key: self.key.clone(),
        };
        Ok(Ticket::new(invite, "Deniz".into()).ok_or("random")?)
    }

    /// The next connection, if someone comes in time.
    fn arrival(&self, time: Duration) -> Outcome<Option<TcpStream>> {
        let listener = self.listener.as_ref().ok_or("the room is closed")?;
        let next = self
            .runtime
            .block_on(async { timeout(time, listener.accept()).await });
        Ok(next.ok().transpose()?.map(|(stream, _)| stream))
    }

    /// Answer a visitor. None when their key is not the one of this room.
    fn answer(&self, mut stream: TcpStream) -> Outcome<Option<Ends>> {
        let secret = async |id: [u8; 16]| (id == self.key.id).then_some(self.key.secret);
        let work = wire::accept(&mut stream, &self.identity, secret);
        let accepted = self
            .runtime
            .block_on(async { timeout(PATIENCE, work).await })?;
        if matches!(accepted, Err(WireError::UnknownKey)) {
            return Ok(None);
        }
        let (sealed, _) = accepted?;
        let (read, write) = stream.into_split();
        let limit = Arc::new(MAX_MESSAGE.into());
        let receiver = Receiver::new(read, sealed.clone(), limit);
        Ok(Some((receiver, Sender::new(write, sealed))))
    }

    fn knock(&self) -> Outcome<Option<Ends>> {
        self.answer(self.arrival(PATIENCE)?.ok_or("nobody came")?)
    }

    fn ends(&self) -> Outcome<Ends> {
        loop {
            // The first visit starts with an own key that no room can know yet.
            if let Some(ends) = self.knock()? {
                return Ok(ends);
            }
        }
    }

    /// Wait for someone with the right key.
    fn visitor(&self) -> Outcome<Line> {
        Ok(Line::new(self.runtime.clone(), self.ends()?))
    }

    /// Nobody connects for a while.
    fn lonely(&self, time: Duration) -> Outcome<bool> {
        Ok(self.arrival(time)?.is_none())
    }
}

/// One connection as the room sees it.
struct Line {
    runtime: Rc<Runtime>,
    packets: UnboundedReceiver<Result<Packet, WireError>>,
    sender: Sender<OwnedWriteHalf>,
}

impl Line {
    fn new(runtime: Rc<Runtime>, (mut receiver, sender): Ends) -> Self {
        let (tx, packets) = unbounded_channel();
        // A packet can only be read as a whole, so the waiting below happens elsewhere.
        runtime.spawn(async move {
            loop {
                let packet = receiver.next().await;
                let end = packet.is_err();
                if tx.send(packet).is_err() || end {
                    return;
                }
            }
        });
        Self {
            runtime,
            packets,
            sender,
        }
    }

    fn say(&mut self, event: &Event) -> Outcome {
        let data = encode(event).ok_or("no text")?;
        Ok(self.runtime.block_on(self.sender.message(&data))?)
    }

    fn give(&mut self, digest: &Checksum, offset: u64, data: &[u8]) -> Outcome {
        let work = self.sender.file(digest, offset, data);
        Ok(self.runtime.block_on(work)?)
    }

    /// The next packet, if one comes in time.
    fn within(&mut self, time: Duration) -> Outcome<Option<Packet>> {
        let next = self
            .runtime
            .block_on(async { timeout(time, self.packets.recv()).await });
        Ok(next.ok().flatten().transpose()?)
    }

    /// The next request, which can also be a sign of life.
    fn any(&mut self) -> Outcome<Request> {
        let packet = self.within(PATIENCE)?;
        let data = take!(packet, Some(Packet::Message(data)) => data);
        Ok(serde_json::from_slice(&data)?)
    }

    fn hear(&mut self) -> Outcome<Request> {
        loop {
            match self.any()? {
                Request::Ping(_) => {}
                request => return Ok(request),
            }
        }
    }

    /// Nothing arrives for a while, not even a sign of life.
    fn silent(&mut self, time: Duration) -> Outcome {
        match self.within(time)? {
            None => Ok(()),
            Some(Packet::Message(data)) => {
                Err(format!("unexpected {}", String::from_utf8_lossy(&data)).into())
            }
            Some(Packet::File { .. }) => Err("an unexpected part of a file".into()),
        }
    }

    /// Nothing but signs of life arrives for a while.
    fn quiet(&mut self, time: Duration) -> Outcome {
        let end = Instant::now() + time;
        while let Some(packet) = self.within(end.saturating_duration_since(Instant::now()))? {
            let data = take!(packet, Packet::Message(data) => data);
            take!(serde_json::from_slice(&data)?, Request::Ping(_) => {});
        }
        Ok(())
    }
}

/// What the room knows about its only visitor and their project.
struct Story {
    me: Uuid,
    epoch: Uuid,
    seq: u64,
    project: ProjectSnapshot,
}

impl Story {
    /// Story of a project with one cube.
    fn new() -> Outcome<(Self, EntityUid)> {
        let entity = EntityUid::generate();
        let mut project = ProjectSnapshot::default();
        let data = cube("Hut");
        project.edit(&[SceneOp::SpawnEntity { entity, data }])?;
        let story = Self {
            me: Uuid::from_u128(7),
            epoch: Uuid::from_u128(8),
            seq: 3,
            project,
        };
        Ok((story, entity))
    }

    fn person(&self, role: Role) -> Person {
        Person {
            id: self.me,
            name: "Deniz".into(),
            color: 1,
            role,
            online: true,
        }
    }

    fn welcome(&self, role: Role) -> Event {
        Event::Welcome(Box::new(Welcome {
            you: self.me,
            name: "Camp".into(),
            epoch: self.epoch,
            people: vec![self.person(role)],
            files: vec![],
            flames: vec![],
            open_previews: false,
        }))
    }

    fn snapshot(&self) -> Event {
        Event::Snapshot {
            seq: self.seq,
            project: Box::new(self.project.clone()),
            settled: vec![],
        }
    }

    fn live(&self) -> Event {
        Event::Live {
            seq: self.seq,
            digest: digest(&self.project),
        }
    }

    /// Accept an edit of the visitor.
    fn commit(&mut self, edit: Edit) -> Outcome<Event> {
        apply(&mut self.project, &edit.changes).map_err(|why| format!("{why:?}"))?;
        self.seq += 1;
        Ok(Event::Commit(Commit {
            seq: self.seq,
            author: self.me,
            edit,
        }))
    }

    /// Everything for someone without a copy of the project.
    fn tell(&self, line: &mut Line, role: Role) -> Outcome {
        line.say(&self.welcome(role))?;
        line.say(&self.snapshot())?;
        line.say(&self.live())
    }

    /// Someone enters for the first time and gets everything.
    fn enter(&self, room: &Room, role: Role, folder: &Path) -> Outcome<(Friend, Line)> {
        let mut friend = Friend::enter(room.ticket()?, ProjectSnapshot::default(), folder)?;
        let mut line = friend.arrive(room)?;
        take!(friend.request(&mut line)?, Request::Hello(_) => {});
        self.tell(&mut line, role)?;
        friend.wait("the room", |f| f.seat.phase() == Phase::Live)?;
        Ok((friend, line))
    }
}

fn cube(name: &str) -> SceneEntity {
    SceneEntity {
        components: Default::default(),
        gameplay: None,
        name: name.into(),
        shape: Shape::Cube,
        transform: Transform {
            translation: [0., 0.5, 0.],
            rotation: [0., 0., 0., 1.],
            scale: [1.; 3],
        },
        color: [0.5; 3],
    }
}

/// Someone in front of an editor.
struct Friend {
    seat: Seat,
    project: ProjectSnapshot,
    /// Everything the editor would have reacted to.
    news: Vec<News>,
}

impl Friend {
    fn enter(ticket: Ticket, mut project: ProjectSnapshot, folder: &Path) -> Outcome<Self> {
        let seat = Seat::enter(ticket, folder.into(), &mut project)?;
        Ok(Self {
            seat,
            project,
            news: vec![],
        })
    }

    fn frame(&mut self) {
        // The tests that expect a blocked edit look at it themselves.
        let _ = self.seat.push(&mut self.project);
        while let Some(news) = self.seat.pull(&mut self.project) {
            self.news.push(news);
        }
    }

    fn wait(&mut self, what: &str, done: impl Fn(&Self) -> bool) -> Outcome {
        let end = Instant::now() + PATIENCE;
        loop {
            self.frame();
            if done(self) {
                return Ok(());
            }
            if Instant::now() > end {
                let (phase, news) = (self.seat.phase(), &self.news);
                return Err(format!("waited too long for {what}: {phase:?} {news:?}").into());
            }
            thread::sleep(Duration::from_millis(2));
        }
    }

    /// Show frames until this person connects.
    fn arrive(&mut self, room: &Room) -> Outcome<Line> {
        let end = Instant::now() + PATIENCE;
        while Instant::now() < end {
            self.frame();
            if let Some(stream) = room.arrival(Duration::from_millis(3))?
                && let Some(ends) = room.answer(stream)?
            {
                return Ok(Line::new(room.runtime.clone(), ends));
            }
        }
        Err(format!("nobody came: {:?} {:?}", self.seat.phase(), self.news).into())
    }

    /// Show frames until the room gets the next request.
    fn request(&mut self, line: &mut Line) -> Outcome<Request> {
        let end = Instant::now() + PATIENCE;
        while Instant::now() < end {
            self.frame();
            let Some(packet) = line.within(Duration::from_millis(3))? else {
                continue;
            };
            let data = take!(packet, Packet::Message(data) => data);
            match serde_json::from_slice(&data)? {
                Request::Ping(_) => {}
                request => return Ok(request),
            }
        }
        Err(format!("the room heard nothing: {:?}", self.news).into())
    }

    fn edit(&mut self, op: SceneOp) -> Outcome<Result<bool, Blocked>> {
        self.project.edit(&[op])?;
        Ok(self.seat.push(&mut self.project))
    }

    fn paint(&mut self, entity: EntityUid, color: [f32; 3]) -> Outcome<Result<bool, Blocked>> {
        self.edit(SceneOp::SetMaterial { entity, color })
    }

    fn color(&self, entity: EntityUid) -> Option<[f32; 3]> {
        self.project.entities().get(&entity).map(|d| d.color)
    }

    fn refusals(&self) -> Vec<(Uuid, Refusal)> {
        let news = self.news.iter();
        news.filter_map(|n| match n {
            News::Refused { edit, why } => Some((edit.id, why.clone())),
            _ => None,
        })
        .collect()
    }
}

/// Next news of a connection without an editor.
fn next(client: &mut Client) -> Outcome<Signal> {
    let end = Instant::now() + PATIENCE;
    while Instant::now() < end {
        if let Some(signal) = client.poll() {
            return Ok(signal);
        }
        thread::sleep(Duration::from_millis(2));
    }
    Err("no news from the connection".into())
}

fn hello() -> Request {
    Request::Hello(Hello {
        name: "Deniz".into(),
        key: None,
        resume: None,
    })
}

/// Connect and say hello without an editor.
fn greet(room: &Room, client: &mut Client) -> Outcome<Line> {
    let mut line = room.visitor()?;
    let key = room.key.id;
    assert_eq!(next(client)?, Signal::Open { key });
    client.send(&hello());
    assert_eq!(line.hear()?, hello());
    Ok(line)
}

/// Announced file with its content.
fn file(n: u8, size: usize) -> (FileInfo, Arc<Vec<u8>>) {
    let byte = |at: usize| (at as u8).wrapping_mul(31) ^ (at >> 8) as u8 ^ n;
    let data: Vec<_> = (0..size).map(byte).collect();
    let info = FileInfo {
        id: EntityUid::generate(),
        digest: Sha256::digest(&data).into(),
        size: size as u64,
        kind: FileKind::Source,
    };
    (info, Arc::new(data))
}

/// The bytes that a room sends for one request.
fn window(data: &[u8], offset: u64) -> &[u8] {
    let start = offset as usize;
    &data[start..(start + FILE_WINDOW as usize).min(data.len())]
}

#[test]
fn nothing_comes_before_the_hello() -> Outcome {
    let dir = tempdir()?;
    let room = Room::open()?;
    let mut client = Client::start(room.visit(false), dir.path().into())?;
    let mut line = room.visitor()?;
    let (info, data) = file(1, 100);
    client.provide(info, data);
    client.fetch(file(2, 100).0);
    client.send(&Request::Leave);
    // An editor that loads a large project can stand still for longer than the pause
    // between two signs of life.
    line.silent(HEARTBEAT + Duration::from_millis(700))?;
    let key = room.key.id;
    assert_eq!(next(&mut client)?, Signal::Open { key });
    client.send(&hello());
    assert_eq!(line.any()?, hello());
    take!(line.any()?, Request::Ping(_) => {});

    // The connection breaks, and the editor sends something before it notices.
    drop(line);
    thread::sleep(MOMENT);
    client.send(&Request::Leave);
    assert_eq!(next(&mut client)?, Signal::Lost(WireError::Closed));
    client.send(&Request::Leave);
    let mut line = room.visitor()?;
    client.send(&Request::Leave);
    line.silent(MOMENT)?;
    assert_eq!(next(&mut client)?, Signal::Open { key });
    client.send(&hello());
    assert_eq!(line.any()?, hello());
    line.quiet(MOMENT)
}

#[test]
fn a_frozen_editor_does_not_open_connection_after_connection() -> Outcome {
    let dir = tempdir()?;
    let room = Room::open()?;
    let mut client = Client::start(room.visit(false), dir.path().into())?;
    // The room gives up, because nobody says hello.
    drop(room.visitor()?);
    assert!(room.lonely(Duration::from_millis(2500))?);
    // The next attempt follows when the editor listens again.
    let key = room.key.id;
    assert_eq!(next(&mut client)?, Signal::Open { key });
    assert_eq!(next(&mut client)?, Signal::Lost(WireError::Closed));
    greet(&room, &mut client)?;
    Ok(())
}

#[test]
fn nobody_connects_after_the_end() -> Outcome {
    let dir = tempdir()?;
    let room = Room::open()?;
    // One attempt could end in time by chance.
    for _ in 0..12 {
        let mut client = Client::start(room.visit(false), dir.path().into())?;
        drop(room.visitor()?);
        take!(next(&mut client)?, Signal::Open { .. } => {});
        assert_eq!(next(&mut client)?, Signal::Lost(WireError::Closed));
        // The connection waits for its next attempt at this moment.
        drop(client);
        assert!(room.lonely(MOMENT)?);
    }
    Ok(())
}

#[test]
fn every_wanted_file_arrives_and_only_a_few_at_a_time() -> Outcome {
    let dir = tempdir()?;
    let room = Room::open()?;
    let (story, _) = Story::new()?;
    let mut client = Client::start(room.visit(false), dir.path().into())?;
    let mut files = vec![file(200, 700_000), file(201, 600_000)];
    files.extend((0..100).map(|n| file(n, 3000 + usize::from(n))));
    files.iter().for_each(|(info, _)| client.fetch(*info));
    let mut line = greet(&room, &mut client)?;
    // The room only listens after everything else arrived.
    line.quiet(MOMENT)?;
    line.say(&story.live())?;
    let all: BTreeMap<_, _> = files.iter().map(|(i, data)| (i.digest, data)).collect();
    let (mut asked, mut running, mut ready) = (vec![], BTreeSet::new(), BTreeSet::new());
    let end = Instant::now() + PATIENCE;
    while ready.len() < files.len() && Instant::now() < end {
        // The editor compares its list again and again.
        for (info, _) in files.iter().filter(|(i, _)| !ready.contains(&i.digest)) {
            client.fetch(*info);
        }
        if let Some(packet) = line.within(Duration::from_millis(2))? {
            let data = take!(packet, Packet::Message(data) => data);
            let part = match serde_json::from_slice(&data)? {
                Request::Ping(_) => continue,
                Request::Fetch { digest, offset } => (digest, offset),
                other => return Err(format!("unexpected {other:?}").into()),
            };
            assert!(!asked.contains(&part), "the same bytes twice");
            asked.push(part);
            let (digest, offset) = part;
            running.insert(digest);
            assert!(running.len() <= 4, "{} files at once", running.len());
            let data = all.get(&digest).ok_or("a file that nobody wants")?;
            let bytes = window(data, offset);
            line.give(&digest, offset, bytes)?;
            if offset as usize + bytes.len() == data.len() {
                running.remove(&digest);
            }
        }
        while let Some(signal) = client.poll() {
            match signal {
                Signal::File(digest) => {
                    ready.insert(digest);
                }
                Signal::Message(Event::Live { .. }) => {}
                other => return Err(format!("unexpected {other:?}").into()),
            }
        }
    }
    assert_eq!(ready.len(), files.len());
    for (info, data) in &files {
        assert!(fs::read(dir.path().join(hex(&info.digest)))? == **data);
    }
    // Most of a scene is complete early, because its small files go first.
    let small: BTreeSet<_> = files[2..].iter().map(|(info, _)| info.digest).collect();
    assert!(
        asked[..100]
            .iter()
            .all(|(digest, _)| small.contains(digest))
    );
    assert_eq!(asked.len(), 100 + 3 + 3);
    Ok(())
}

#[test]
fn a_download_continues_whatever_happens_in_the_middle_of_a_window() -> Outcome {
    let dir = tempdir()?;
    let room = Room::open()?;
    let (story, _) = Story::new()?;
    let mut client = Client::start(room.visit(false), dir.path().into())?;
    let (info, data) = file(1, 700_000);
    let digest = info.digest;
    let mut line = greet(&room, &mut client)?;
    line.say(&story.live())?;
    take!(next(&mut client)?, Signal::Message(Event::Live { .. }) => {});
    client.fetch(info);
    assert_eq!(line.hear()?, Request::Fetch { digest, offset: 0 });
    let half = FILE_WINDOW / 2;
    let progress = |client: &Client, done: u64| -> Outcome {
        let end = Instant::now() + PATIENCE;
        while client.downloads().done != done {
            if Instant::now() > end {
                return Err(format!("no progress: {:?}", client.downloads()).into());
            }
            thread::sleep(Duration::from_millis(2));
        }
        Ok(())
    };
    line.give(&digest, 0, &data[..half as usize])?;
    progress(&client, half)?;
    let want = Transfer {
        done: half,
        total: info.size,
        files: 1,
    };
    assert_eq!(client.downloads(), want);
    // Someone else announces the same file, so the editor asks for it once more.
    client.fetch(info);
    client.fetch(info);
    line.quiet(MOMENT)?;
    let offset = FILE_WINDOW;
    line.give(&digest, half, &data[half as usize..offset as usize])?;
    assert_eq!(line.hear()?, Request::Fetch { digest, offset });

    // The connection breaks after a part of the second window.
    let offset = FILE_WINDOW + 100_000;
    let part = &data[FILE_WINDOW as usize..offset as usize];
    line.give(&digest, FILE_WINDOW, part)?;
    progress(&client, offset)?;
    drop(line);
    assert_eq!(next(&mut client)?, Signal::Lost(WireError::Closed));
    client.fetch(info);
    let mut line = greet(&room, &mut client)?;
    line.say(&story.live())?;
    assert_eq!(line.hear()?, Request::Fetch { digest, offset });
    line.give(&digest, offset, window(&data, offset))?;
    let offset = offset + FILE_WINDOW;
    assert_eq!(line.hear()?, Request::Fetch { digest, offset });
    line.give(&digest, offset, window(&data, offset))?;
    take!(next(&mut client)?, Signal::Message(Event::Live { .. }) => {});
    assert_eq!(next(&mut client)?, Signal::File(digest));
    assert!(fs::read(dir.path().join(hex(&digest)))? == *data);
    assert_eq!(client.downloads(), Transfer::default());
    Ok(())
}

#[test]
fn a_file_that_the_room_lost_fails_and_can_be_fetched_again() -> Outcome {
    let dir = tempdir()?;
    let room = Room::open()?;
    let (story, _) = Story::new()?;
    let mut client = Client::start(room.visit(false), dir.path().into())?;
    let ((small, data), (large, rest)) = (file(1, 5000), file(2, 300_000));
    let mut line = greet(&room, &mut client)?;
    line.say(&story.live())?;
    take!(next(&mut client)?, Signal::Message(Event::Live { .. }) => {});
    client.fetch(large);
    let digest = large.digest;
    assert_eq!(line.hear()?, Request::Fetch { digest, offset: 0 });
    line.give(&digest, 0, window(&rest, 0))?;
    let offset = FILE_WINDOW;
    assert_eq!(line.hear()?, Request::Fetch { digest, offset });
    // An answer about a file that nobody waits for means nothing.
    line.say(&Event::Missing(small.digest))?;
    line.say(&Event::Missing(digest))?;
    let lost = Signal::FileFailed(digest, DepotError::Missing);
    assert_eq!(next(&mut client)?, lost);
    assert_eq!(client.downloads(), Transfer::default());

    // Everything else goes on.
    client.fetch(small);
    let wanted = Request::Fetch {
        digest: small.digest,
        offset: 0,
    };
    assert_eq!(line.hear()?, wanted);
    line.give(&small.digest, 0, &data)?;
    assert_eq!(next(&mut client)?, Signal::File(small.digest));
    line.say(&Event::Missing(small.digest))?;

    // Someone uploads the lost file again, and the first part is still here.
    client.fetch(large);
    assert_eq!(line.hear()?, Request::Fetch { digest, offset });
    line.give(&digest, offset, window(&rest, offset))?;
    assert_eq!(next(&mut client)?, Signal::File(digest));
    assert!(fs::read(dir.path().join(hex(&digest)))? == *rest);
    Ok(())
}

#[test]
fn offers_follow_the_connection_and_the_permission() -> Outcome {
    let dir = tempdir()?;
    let room = Room::open()?;
    let (story, _) = Story::new()?;
    let (mut friend, mut line) = story.enter(&room, Role::Viewer, dir.path())?;
    let (info, data) = file(1, 300_000);
    // The same content is used as a file and as a model.
    let twin = FileInfo {
        id: EntityUid::generate(),
        kind: FileKind::Model,
        ..info
    };
    for info in [info, twin, info] {
        friend.seat.provide(info, data.clone());
    }
    let offers = [Request::Offer(info), Request::Offer(twin)];
    for offer in &offers {
        assert_eq!(friend.request(&mut line)?, *offer);
    }
    // The room ignores a viewer, so it has to hear about the files again.
    line.quiet(MOMENT)?;
    line.say(&Event::People(vec![story.person(Role::Editor)]))?;
    for offer in &offers {
        assert_eq!(friend.request(&mut line)?, *offer);
    }
    let digest = info.digest;
    let mut got = vec![];
    while got.len() < data.len() {
        let offset = got.len() as u64;
        line.say(&Event::Want { digest, offset })?;
        let end = got.len() + window(&data, offset).len();
        while got.len() < end {
            let packet = line.within(PATIENCE)?;
            let (at, bytes) =
                take!(packet, Some(Packet::File { offset, data, .. }) => (offset, data));
            assert_eq!(at, got.len() as u64);
            got.extend(bytes);
        }
    }
    assert!(got == *data);
    let sent = Transfer {
        done: info.size,
        total: info.size,
        files: 1,
    };
    friend.wait("the progress", |f| f.seat.uploads() == sent)?;
    line.say(&Event::Stored(info))?;
    friend.wait("the delivery", |f| f.news.contains(&News::Delivered(info)))?;
    assert_eq!(friend.seat.uploads().files, 1);

    // Another connection only hears about the one that is still open.
    drop(line);
    friend.wait("the loss", |f| f.seat.phase() != Phase::Live)?;
    let mut line = friend.arrive(&room)?;
    take!(friend.request(&mut line)?, Request::Hello(_) => {});
    line.quiet(MOMENT)?;
    story.tell(&mut line, Role::Editor)?;
    assert_eq!(friend.request(&mut line)?, offers[1]);
    line.quiet(MOMENT)?;
    line.say(&Event::NoSpace(twin))?;
    friend.wait("the answer", |f| f.news.contains(&News::NoSpace(twin)))?;
    assert_eq!(friend.seat.uploads(), Transfer::default());

    // The list of the room is complete, also when it becomes shorter.
    line.say(&Event::File(info))?;
    friend.wait("the file", |f| f.seat.files() == [info])?;
    line.say(&Event::Files(vec![]))?;
    friend.wait("the shorter list", |f| f.news.contains(&News::Files))?;
    assert!(friend.seat.files().is_empty());
    Ok(())
}

#[test]
fn a_whole_project_of_files_can_be_offered_and_sent_at_once() -> Outcome {
    let dir = tempdir()?;
    let room = Room::open()?;
    let (story, _) = Story::new()?;
    let mut client = Client::start(room.visit(false), dir.path().into())?;
    let files: Vec<_> = (0..128).map(|n| file(n, 2000 + usize::from(n))).collect();
    for (info, data) in &files {
        client.provide(*info, data.clone());
    }
    let mut line = greet(&room, &mut client)?;
    line.quiet(MOMENT)?;
    line.say(&story.live())?;
    let mut offered = BTreeSet::new();
    while offered.len() < files.len() {
        let info = take!(line.hear()?, Request::Offer(info) => info);
        assert!(offered.insert(info.digest), "the same offer twice");
    }
    line.quiet(MOMENT)?;
    for (info, _) in &files {
        let digest = info.digest;
        line.say(&Event::Want { digest, offset: 0 })?;
    }
    let mut got = BTreeMap::new();
    while got.len() < files.len() {
        match line.within(PATIENCE)? {
            Some(Packet::File { digest, data, .. }) => got.insert(digest, data),
            Some(Packet::Message(_)) => continue,
            None => return Err(format!("only {} files came", got.len()).into()),
        };
    }
    for (info, data) in &files {
        assert!(got.get(&info.digest) == Some(&**data));
    }
    Ok(())
}

#[test]
fn a_closed_room_stays_closed_until_it_answers_again() -> Outcome {
    let dir = tempdir()?;
    let mut room = Room::open()?;
    let (story, _) = Story::new()?;
    let mut client = Client::start(room.visit(false), dir.path().into())?;
    let mut line = greet(&room, &mut client)?;
    line.say(&Event::Denied(Denial::Closed))?;
    drop(line);
    room.close();
    let closed = Signal::Lost(WireError::RoomClosed);
    assert_eq!(next(&mut client)?, closed);
    // Nobody answers for a while, and the reason stays the same.
    assert_eq!(next(&mut client)?, closed);
    room.reopen()?;
    client.hurry();
    let end = Instant::now() + PATIENCE;
    let stream = loop {
        // One more attempt can have failed in the meantime.
        while let Some(signal) = client.poll() {
            assert_eq!(signal, closed);
        }
        if let Some(stream) = room.arrival(Duration::from_millis(20))? {
            break stream;
        }
        if Instant::now() > end {
            return Err("nobody came back".into());
        }
    };
    let ends = room.answer(stream)?.ok_or("the wrong key")?;
    let mut line = Line::new(room.runtime.clone(), ends);
    take!(next(&mut client)?, Signal::Open { .. } => {});
    client.send(&hello());
    assert_eq!(line.hear()?, hello());
    line.say(&story.welcome(Role::Editor))?;
    take!(next(&mut client)?, Signal::Message(Event::Welcome(_)) => {});
    // From here on, a broken connection is a broken connection.
    drop(line);
    assert_eq!(next(&mut client)?, Signal::Lost(WireError::Closed));
    Ok(())
}

#[test]
fn what_a_denial_means_depends_on_an_earlier_visit() -> Outcome {
    let dir = tempdir()?;
    let room = Room::open()?;
    let (story, _) = Story::new()?;
    // Someone new has to ask again when there is more space.
    let mut client = Client::start(room.visit(false), dir.path().into())?;
    let mut line = greet(&room, &mut client)?;
    line.say(&Event::Denied(Denial::Full))?;
    let full = Signal::Ended(End::Denied(Denial::Full));
    assert_eq!(next(&mut client)?, full);

    // Someone who lost the connection waits for a place.
    let mut client = Client::start(room.visit(false), dir.path().into())?;
    let mut line = greet(&room, &mut client)?;
    line.say(&story.welcome(Role::Editor))?;
    take!(next(&mut client)?, Signal::Message(Event::Welcome(_)) => {});
    line.say(&Event::Denied(Denial::Slow))?;
    drop(line);
    assert_eq!(next(&mut client)?, Signal::Lost(WireError::Closed));
    let mut line = greet(&room, &mut client)?;
    line.say(&Event::Denied(Denial::Full))?;
    drop(line);
    assert_eq!(next(&mut client)?, Signal::Lost(WireError::Busy));
    let mut line = greet(&room, &mut client)?;
    line.say(&Event::Denied(Denial::Removed))?;
    let removed = Signal::Ended(End::Denied(Denial::Removed));
    assert_eq!(next(&mut client)?, removed);
    assert!(room.lonely(Duration::from_millis(900))?);
    Ok(())
}

#[test]
fn another_room_at_one_address_does_not_end_the_visit() -> Outcome {
    let dir = tempdir()?;
    let other = Room::open()?;
    // The link belongs to a room that is not here right now. IPv6 of this computer stands
    // for its second address, where nobody listens.
    let link = |hosts: &[&str], known: bool| -> Outcome<Visit> {
        let mut address = other.address();
        address.hosts = hosts.iter().map(|&host| host.into()).collect();
        address.identity = Identity::generate().ok_or("random")?.public;
        Ok(Visit {
            address,
            keys: vec![Key::generate().ok_or("random")?],
            known,
        })
    };
    let unknown = WireError::UnknownKey;
    for (hosts, attempts) in [(["127.0.0.1", "::1"], 2), (["::1", "127.0.0.1"], 1)] {
        let mut client = Client::start(link(&hosts, false)?, dir.path().into())?;
        for _ in 0..attempts {
            assert!(other.knock()?.is_none());
            assert_eq!(next(&mut client)?, Signal::Lost(unknown));
        }
    }
    // Someone who was in the room knows that it exists.
    let mut client = Client::start(link(&["127.0.0.1"], true)?, dir.path().into())?;
    for _ in 0..2 {
        assert!(other.knock()?.is_none());
        assert_eq!(next(&mut client)?, Signal::Lost(unknown));
    }
    drop(client);
    // Without any of this, the invitation is wrong.
    let mut client = Client::start(link(&["127.0.0.1"], false)?, dir.path().into())?;
    assert!(other.knock()?.is_none());
    assert_eq!(next(&mut client)?, Signal::Ended(End::Wire(unknown)));
    Ok(())
}

#[test]
fn the_last_messages_arrive_although_the_room_keeps_talking() -> Outcome {
    let dir = tempdir()?;
    let room = Room::open()?;
    let mut client = Client::start(room.visit(false), dir.path().into())?;
    let (mut receiver, mut sender) = room.ends()?;
    let key = room.key.id;
    assert_eq!(next(&mut client)?, Signal::Open { key });
    client.send(&hello());
    let edits: Vec<_> = (0..40).map(|_| Edit::new(vec![])).collect();
    for edit in &edits {
        client.send(&Request::Submit(edit.clone()));
    }
    let leaving = thread::spawn(move || client.finish());
    let noise = encode(&Event::Files(vec![file(1, 10).0; 2000])).ok_or("no text")?;
    let work = async {
        let talk = async {
            while sender.message(&noise).await.is_ok() {
                // Both directions share one thread here. A room reads and writes in turns.
                tokio::task::yield_now().await;
            }
            std::future::pending::<()>().await;
        };
        let listen = async {
            // The room is still busy with something else.
            tokio::time::sleep(Duration::from_millis(300)).await;
            let mut heard = vec![];
            loop {
                let packet = receiver.next().await?;
                let data = take!(packet, Packet::Message(data) => data);
                match serde_json::from_slice(&data)? {
                    Request::Ping(_) => {}
                    Request::Leave => return Outcome::Ok(heard),
                    request => heard.push(request),
                }
            }
        };
        tokio::select! {
            heard = listen => heard,
            () = talk => Err("the talk ended".into()),
        }
    };
    let heard = room
        .runtime
        .block_on(async { timeout(PATIENCE, work).await })??;
    drop((receiver, sender));
    let mut sent = vec![hello()];
    sent.extend(edits.into_iter().map(Request::Submit));
    assert_eq!(heard, sent);
    leaving.join().map_err(|_| "the connection failed")?;
    Ok(())
}

#[test]
fn someone_who_becomes_a_viewer_gets_the_open_edits_back() -> Outcome {
    let dir = tempdir()?;
    let room = Room::open()?;
    let (mut story, id) = Story::new()?;
    let (mut friend, mut line) = story.enter(&room, Role::Editor, dir.path())?;
    let mut transform = cube("Hut").transform;
    transform.translation[0] = 5.;
    let shift = SceneOp::UpdateTransform {
        entity: id,
        transform,
    };
    assert_eq!(friend.edit(shift)?, Ok(true));
    assert_eq!(friend.paint(id, RED)?, Ok(true));
    let first = take!(friend.request(&mut line)?, Request::Submit(edit) => edit);
    let second = take!(friend.request(&mut line)?, Request::Submit(edit) => edit);
    // The room accepts the first one, and the connection breaks before the answer.
    let ids = [first.id, second.id];
    let answer = story.commit(first)?;
    drop(line);
    friend.wait("the loss", |f| f.seat.phase() != Phase::Live)?;
    let mut line = friend.arrive(&room)?;
    let hello = take!(friend.request(&mut line)?, Request::Hello(hello) => hello);
    let resume = hello
        .resume
        .ok_or("the room does not learn where to continue")?;
    assert_eq!(resume.waiting, ids);
    // In the meantime the owner made a viewer of the person.
    line.say(&story.welcome(Role::Viewer))?;
    line.say(&answer)?;
    line.say(&story.live())?;
    friend.wait("the answers", |f| {
        f.seat.phase() == Phase::Live && f.seat.waiting() == 0
    })?;
    // Only the edit that the room never saw is gone, and the other one can be undone.
    assert_eq!(friend.refusals(), [(ids[1], Refusal::ReadOnly)]);
    assert_eq!(friend.seat.past().available(), [true, false]);
    assert_eq!(digest(&friend.project), digest(&story.project));
    assert_eq!(friend.color(id), Some([0.5; 3]));
    line.quiet(MOMENT)?;
    assert_eq!(friend.paint(id, BLUE)?, Err(Blocked::ReadOnly));
    assert_eq!(friend.color(id), Some([0.5; 3]));

    // The same happens without an interruption.
    line.say(&Event::People(vec![story.person(Role::Editor)]))?;
    friend.wait("the permission", |f| f.seat.role() == Role::Editor)?;
    friend.news.clear();
    assert_eq!(friend.paint(id, BLUE)?, Ok(true));
    let third = take!(friend.request(&mut line)?, Request::Submit(edit) => edit);
    assert_eq!(friend.color(id), Some(BLUE));
    line.say(&Event::People(vec![story.person(Role::Viewer)]))?;
    let (id3, why) = (third.id, Refusal::ReadOnly);
    // The answer of the room comes later and changes nothing.
    line.say(&Event::Refused { id: id3, why })?;
    line.say(&Event::OpenPreviews(true))?;
    friend.wait("the last message", |f| f.seat.open_previews())?;
    assert_eq!(friend.refusals(), [(id3, Refusal::ReadOnly)]);
    assert_eq!(friend.color(id), Some([0.5; 3]));
    assert_eq!(friend.seat.waiting(), 0);
    Ok(())
}

#[test]
fn own_work_stays_out_of_a_room_whose_project_is_still_on_its_way() -> Outcome {
    let dir = tempdir()?;
    let room = Room::open()?;
    let (story, id) = Story::new()?;
    // The editor still shows the own project of the person.
    let entity = EntityUid::generate();
    let mut own = ProjectSnapshot::default();
    let data = cube("Mine");
    own.edit(&[SceneOp::SpawnEntity { entity, data }])?;
    let mut friend = Friend::enter(room.ticket()?, own.clone(), dir.path())?;
    let mut line = friend.arrive(&room)?;
    take!(friend.request(&mut line)?, Request::Hello(_) => {});
    line.say(&story.welcome(Role::Editor))?;
    friend.wait("the welcome", |f| f.seat.role() == Role::Editor)?;
    assert_eq!(friend.paint(entity, RED)?, Err(Blocked::ReadOnly));
    assert_eq!(digest(&friend.project), digest(&own));
    assert_eq!(friend.seat.waiting(), 0);
    line.quiet(MOMENT)?;
    line.say(&story.snapshot())?;
    line.say(&story.live())?;
    friend.wait("the project", |f| f.seat.phase() == Phase::Live)?;
    assert_eq!(digest(&friend.project), digest(&story.project));
    assert_eq!(friend.paint(id, RED)?, Ok(true));
    let edit = take!(friend.request(&mut line)?, Request::Submit(edit) => edit);
    assert_eq!(edit.changes.len(), 1);
    Ok(())
}

#[test]
fn a_drag_is_renewed_and_its_end_is_told_at_once() -> Outcome {
    let dir = tempdir()?;
    let room = Room::open()?;
    let (story, id) = Story::new()?;
    let (mut friend, mut line) = story.enter(&room, Role::Editor, dir.path())?;
    let start = Instant::now();
    let at = |ms: u64| start + Duration::from_millis(ms);
    let (hand, nothing) = (BTreeSet::from([id]), BTreeSet::new());
    let held = Request::Hold(vec![id]);
    friend.seat.hold(hand.clone(), at(0));
    friend.seat.hold(hand.clone(), at(16));
    assert_eq!(friend.request(&mut line)?, held);
    friend.seat.hold(hand.clone(), at(1100));
    assert_eq!(friend.request(&mut line)?, held);
    // The others can take the object in the next moment.
    friend.seat.hold(nothing.clone(), at(1116));
    assert_eq!(friend.request(&mut line)?, Request::Hold(vec![]));

    // Someone else was faster. The question is only repeated after a while.
    friend.seat.hold(hand.clone(), at(2000));
    assert_eq!(friend.request(&mut line)?, held);
    let by = Uuid::from_u128(9);
    line.say(&Event::HoldRefused { by })?;
    friend.wait("the refusal", |f| {
        f.news.contains(&News::HoldRefused { by })
    })?;
    friend.seat.hold(hand.clone(), at(2016));
    friend.seat.hold(nothing, at(2032));
    line.quiet(MOMENT)?;
    friend.seat.hold(hand, at(3100));
    assert_eq!(friend.request(&mut line)?, held);

    // The room accepts no longer list.
    let many = (0..MAX_HELD + 9).map(|_| EntityUid::generate()).collect();
    friend.seat.hold(many, at(3116));
    let list = take!(friend.request(&mut line)?, Request::Hold(list) => list);
    assert_eq!(list.len(), MAX_HELD);
    Ok(())
}

#[test]
fn what_the_room_would_reject_is_not_sent() -> Outcome {
    let dir = tempdir()?;
    let room = Room::open()?;
    let (story, entity) = Story::new()?;
    let (mut friend, mut line) = story.enter(&room, Role::Editor, dir.path())?;
    let suggest = |data: SceneEntity| -> Outcome<Vec<Change>> {
        let mut next = story.project.clone();
        next.edit(&[SceneOp::Replace { entity, data }])?;
        Ok(diff(&story.project, &next))
    };
    let mut red = cube("Hut");
    red.color = RED;
    let good = suggest(red)?;
    friend.seat.preview(Some(good.clone()));
    let shown = Request::Preview(Some(good.clone()));
    assert_eq!(friend.request(&mut line)?, shown);
    // The next proposal is too long, so the old one disappears and nothing replaces it.
    let one = good.first().ok_or("no change")?;
    let long = vec![one.clone(); MAX_PREVIEW + 1];
    friend.seat.preview(Some(long.clone()));
    assert_eq!(friend.request(&mut line)?, Request::Preview(None));
    friend.seat.preview(Some(long));
    friend.seat.preview(None);
    let mut strange = good.clone();
    if let Some(Change::Object {
        after: Some(data), ..
    }) = strange.first_mut()
    {
        data.name = "x".repeat(500);
    }
    friend.seat.preview(Some(strange));

    let mut picture = Presence {
        scene: "Camp".into(),
        eye: [1.; 3],
        target: [0.; 3],
        cursor: None,
        selection: vec![],
        moving: vec![],
        activity: Activity::Ai(AiStage::Working),
        subject: None,
    };
    picture.eye[0] = f32::NAN;
    friend.seat.present(&picture);
    line.quiet(MOMENT)?;
    // A strange name does not hide the rest of the picture.
    picture.eye[0] = 1.;
    picture.subject = Some("Hut\u{202e}".into());
    friend.seat.present(&picture);
    picture.subject = Some("Hut".into());
    assert_eq!(friend.request(&mut line)?, Request::Presence(picture));
    Ok(())
}

#[test]
fn a_proposal_that_cannot_be_drawn_is_not_shown() -> Outcome {
    let dir = tempdir()?;
    let room = Room::open()?;
    let (story, id) = Story::new()?;
    let (mut friend, mut line) = story.enter(&room, Role::Editor, dir.path())?;
    let who = Uuid::from_u128(9);
    let suggest = |name: &str| {
        let change = Change::Object {
            scene: story.project.active_scene().into(),
            id,
            before: Some(Box::new(cube("Hut"))),
            after: Some(Box::new(cube(name))),
        };
        Some(vec![change])
    };
    let (good, strange) = (suggest("House"), suggest(&"x".repeat(500)));
    let many = good.iter().flatten().cycle().take(MAX_PREVIEW + 1);
    let many = Some(many.cloned().collect());
    for bad in [strange, many] {
        let changes = good.clone();
        line.say(&Event::Preview { who, changes })?;
        friend.wait("the proposal", |f| {
            f.seat.previews().get(&who) == good.as_ref()
        })?;
        line.say(&Event::Preview { who, changes: bad })?;
        friend.wait("the end of the proposal", |f| f.seat.previews().is_empty())?;
        assert_eq!(friend.seat.phase(), Phase::Live);
    }
    Ok(())
}

#[test]
fn a_copy_that_never_fits_ends_the_visit_for_good() -> Outcome {
    let dir = tempdir()?;
    let room = Room::open()?;
    let (story, _) = Story::new()?;
    let mut friend = Friend::enter(room.ticket()?, ProjectSnapshot::default(), dir.path())?;
    for round in 0..4 {
        let mut line = friend.arrive(&room)?;
        let hello = take!(friend.request(&mut line)?, Request::Hello(hello) => hello);
        // The room sends everything again when the copy did not fit.
        let epoch = hello.resume.map(|resume| resume.epoch);
        assert_eq!(epoch, (round > 0).then_some(Uuid::nil()));
        line.say(&story.welcome(Role::Editor))?;
        line.say(&story.snapshot())?;
        let wrong = Event::Live {
            seq: story.seq,
            digest: [0; 32],
        };
        line.say(&wrong)?;
        // The connection breaks in the same moment, so both news arrive together.
        drop(line);
        thread::sleep(MOMENT);
        friend.frame();
        if round < 3 {
            assert_ne!(friend.seat.phase(), Phase::Mismatch);
        }
    }
    friend.wait("the end", |f| f.seat.phase() == Phase::Mismatch)?;
    assert!(room.lonely(Duration::from_millis(900))?);
    friend.frame();
    assert_eq!(friend.seat.phase(), Phase::Mismatch);
    Ok(())
}

/// A link can lead to a program that only pretends to be a room.
#[test]
fn a_room_cannot_fill_the_memory_of_a_guest() -> Outcome {
    let dir = tempdir()?;
    let room = Room::open()?;
    let (story, _) = Story::new()?;
    let who = |n: usize| Uuid::from_u128(n as u128);
    let people = |count: usize| {
        let person = |n| Person {
            id: who(n),
            ..story.person(Role::Editor)
        };
        Event::People((0..count).map(person).collect())
    };
    let hold = |n: usize, count: usize| Event::Held {
        who: who(n),
        objects: (0..count).map(|_| EntityUid::generate()).collect(),
    };
    let look = |n: usize| Event::Presence {
        who: who(n),
        seen: Some(Presence {
            scene: "Ana".into(),
            eye: [0.; 3],
            target: [0.; 3],
            cursor: None,
            selection: vec![],
            moving: vec![],
            activity: Activity::Looking,
            subject: None,
        }),
    };
    let suggest = |n: usize| Event::Preview {
        who: who(n),
        changes: Some(vec![]),
    };
    let links = |count: usize| {
        let link = Invitation {
            key: room.key.clone(),
            role: Role::Viewer,
            expires: 0,
            uses: 1,
            revoked: false,
        };
        Event::Invitations(vec![link; count])
    };
    let files = (0..=MAX_FILE_COUNT).map(|n| Event::File(file(n as u8, n + 1).0));
    // Everything but the last message fits.
    let floods: [(&str, Vec<Event>); 7] = [
        ("files", files.collect()),
        ("pictures", (0..=MAX_PEOPLE).map(look).collect()),
        ("holders", (0..=MAX_PEOPLE).map(|n| hold(n, 1)).collect()),
        ("proposals", (0..=MAX_PEOPLE).map(suggest).collect()),
        ("held", vec![hold(1, MAX_HELD), hold(1, MAX_HELD + 1)]),
        ("people", vec![people(MAX_PEOPLE), people(MAX_PEOPLE + 1)]),
        ("links", vec![links(MAX_INVITES), links(MAX_INVITES + 1)]),
    ];
    for (what, flood) in floods {
        let mut client = Client::start(room.visit(false), dir.path().into())?;
        let mut line = greet(&room, &mut client)?;
        for event in &flood {
            line.say(event)?;
        }
        for _ in 1..flood.len() {
            take!(next(&mut client)?, Signal::Message(_) => {});
        }
        let end = next(&mut client)?;
        assert_eq!(end, Signal::Lost(WireError::Invalid), "{what}");
    }
    Ok(())
}

#[test]
fn a_room_cannot_fill_the_disk_of_a_guest() -> Outcome {
    let dir = tempdir()?;
    let room = Room::open()?;
    let mut client = Client::start(room.visit(false), dir.path().into())?;
    let mut line = greet(&room, &mut client)?;
    line.say(&Event::Live {
        seq: 0,
        digest: [0; 32],
    })?;
    take!(next(&mut client)?, Signal::Message(Event::Live { .. }) => {});
    let mut announced = 0;
    let refusal = loop {
        // A room holds all of its files at the same time, so nobody needs many times more.
        assert!(
            announced <= 8 * MAX_FILES,
            "no limit after {announced} bytes"
        );
        client.fetch(FileInfo {
            digest: Sha256::digest(announced.to_le_bytes()).into(),
            size: MAX_FILE,
            ..file(1, 1).0
        });
        let error = loop {
            if let Some(signal) = client.poll() {
                break take!(signal, Signal::FileFailed(_, error) => error);
            }
            if let Some(Packet::Message(data)) = line.within(Duration::from_millis(2))?
                && let Request::Fetch { digest, .. } = serde_json::from_slice(&data)?
            {
                line.say(&Event::Missing(digest))?;
            }
        };
        if error != DepotError::Missing {
            break error;
        }
        announced += MAX_FILE;
    };
    assert_eq!(announced, 8 * MAX_FILES, "{refusal}");
    Ok(())
}

#[test]
fn a_room_cannot_show_endless_or_hidden_names() -> Outcome {
    let dir = tempdir()?;
    let room = Room::open()?;
    let (story, _) = Story::new()?;
    let mut friend = Friend::enter(room.ticket()?, ProjectSnapshot::default(), dir.path())?;
    let mut line = friend.arrive(&room)?;
    take!(friend.request(&mut line)?, Request::Hello(_) => {});
    let mut welcome = take!(story.welcome(Role::Editor), Event::Welcome(welcome) => welcome);
    let long = "x".repeat(100_000);
    welcome.name = format!("Ca\u{202e}mp {long}");
    welcome.people[0].name = format!("De\u{200b}niz {long}");
    line.say(&Event::Welcome(welcome))?;
    line.say(&story.snapshot())?;
    line.say(&story.live())?;
    friend.wait("the room", |f| f.seat.phase() == Phase::Live)?;
    let title = friend.seat.ticket().title.clone();
    let name = friend.seat.people()[0].name.clone();
    assert!(title.starts_with("Camp x") && title.chars().count() <= 64);
    assert!(name.starts_with("Deniz x") && name.chars().count() <= 64);
    Ok(())
}

#[test]
fn a_room_that_never_stops_talking_does_not_hold_a_frame() -> Outcome {
    let dir = tempdir()?;
    let room = Room::open()?;
    let (mut story, id) = Story::new()?;
    let spawn = |_| SceneOp::SpawnEntity {
        entity: EntityUid::generate(),
        data: cube("Taş"),
    };
    let stones: Vec<_> = (0..2_000).map(spawn).collect();
    story.project.edit(&stones)?;
    let (mut friend, mut line) = story.enter(&room, Role::Editor, dir.path())?;
    let (tell, frames) = std::sync::mpsc::channel();
    thread::spawn(move || {
        // The room has a lead, so its next message is always there.
        thread::sleep(MOMENT);
        loop {
            friend.frame();
            if tell.send(()).is_err() {
                return;
            }
        }
    });
    let paint = |color| SceneEntity {
        color,
        ..cube("Hut")
    };
    let mut coats = [paint([0.5; 3]), paint([0.25; 3])];
    let begin = Instant::now();
    while begin.elapsed() < Duration::from_secs(4) {
        let change = Change::Object {
            scene: story.project.active_scene().into(),
            id,
            before: Some(Box::new(coats[0].clone())),
            after: Some(Box::new(coats[1].clone())),
        };
        coats.swap(0, 1);
        story.seq += 1;
        line.say(&Event::Commit(Commit {
            seq: story.seq,
            author: Uuid::from_u128(9),
            edit: Edit::new(vec![change]),
        }))?;
    }
    let shown = frames.try_iter().count();
    assert!(shown > 20, "only {shown} frames in four seconds");
    Ok(())
}
