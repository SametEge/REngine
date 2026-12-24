//! A room on this computer with real connections, and people who use it like the editor.
//! Everything listens on 127.0.0.1 only.
#![allow(dead_code)]

pub mod line;
pub mod stage;
pub mod visitor;

use std::{
    collections::BTreeSet,
    error::Error,
    io::{Read, Write},
    net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use rengine_collab::{
    change::digest,
    link::{Address, Invite},
    message::{Key, Person, Request, Role},
    seat::{News, Phase, Seat, Ticket},
};
use rengine_core::{EntityUid, ProjectSnapshot, SceneEntity, SceneOp, Shape, Transform};
use rengine_server::{Host, Setup, create};
use serde_json::Value;
use tempfile::TempDir;
use uuid::Uuid;

pub type Outcome<T = ()> = Result<T, Box<dyn Error>>;

/// Longest wait for anything in these tests.
pub const PATIENCE: Duration = Duration::from_secs(20);

pub fn local(port: u16) -> SocketAddr {
    (Ipv4Addr::LOCALHOST, port).into()
}

/// Named cube at a place.
pub fn cube(name: &str, x: f32) -> SceneEntity {
    SceneEntity {
        components: Default::default(),
        gameplay: None,
        name: name.into(),
        shape: Shape::Cube,
        transform: Transform {
            translation: [x, 0.5, 0.],
            rotation: [0., 0., 0., 1.],
            scale: [1.; 3],
        },
        color: [0.5; 3],
    }
}

/// Project with cubes next to each other. Returns their identities in order.
pub fn sample(count: usize) -> Outcome<(ProjectSnapshot, Vec<EntityUid>)> {
    let mut project = ProjectSnapshot::default();
    let (mut ops, mut ids) = (vec![], vec![]);
    for n in 0..count {
        let entity = EntityUid::generate();
        let data = cube(&format!("Cube {n:02}"), n as f32);
        ops.push(SceneOp::SpawnEntity { entity, data });
        ids.push(entity);
    }
    if !ops.is_empty() {
        project.edit(&ops)?;
    }
    Ok((project, ids))
}

/// Room of these tests.
pub struct Party {
    pub dir: TempDir,
    pub host: Option<Host>,
    pub address: Address,
    pub owner_key: Key,
    start: ProjectSnapshot,
    seats: u32,
}

impl Party {
    /// Open a room for a project.
    pub fn open(project: &ProjectSnapshot) -> Outcome<Self> {
        let dir = tempfile::tempdir()?;
        let owner_key = Key::generate().ok_or("random")?;
        let id = Uuid::new_v4();
        let setup = Setup {
            id,
            name: "Test project".into(),
            project: project.clone(),
            flames: vec![],
            owner: "Samet".into(),
            key: owner_key.clone(),
            files: vec![],
        };
        let folder = dir.path().join("room");
        let identity = create(&folder, setup)?;
        let host = Host::start(&folder, local(0))?;
        let port = host.address().port();
        Ok(Self {
            dir,
            host: Some(host),
            address: Address {
                room: id,
                identity,
                hosts: vec!["127.0.0.1".into()],
                port,
            },
            owner_key,
            start: project.clone(),
            seats: 0,
        })
    }

    pub fn folder(&self) -> PathBuf {
        self.dir.path().join("room")
    }

    /// End the room like a closed editor.
    pub fn close(&mut self) -> Outcome {
        if let Some(host) = self.host.take() {
            host.close()?;
        }
        Ok(())
    }

    /// Open the same room again on the same port.
    pub fn reopen(&mut self) -> Outcome {
        self.host = Some(Host::start(&self.folder(), local(self.address.port))?);
        Ok(())
    }

    fn seat_folder(&mut self) -> PathBuf {
        self.seats += 1;
        self.dir.path().join(format!("seat {}", self.seats))
    }

    /// The owner enters with the project that opened the room.
    pub fn owner(&mut self) -> Outcome<Friend> {
        let ticket = Ticket::owner(
            self.address.clone(),
            self.owner_key.clone(),
            "Samet".into(),
            "Test project".into(),
            self.start.clone(),
        );
        let folder = self.seat_folder();
        let mut owner = Friend::enter(ticket, folder)?;
        wait("the owner to enter", &mut [&mut owner], |f| f[0].live())?;
        Ok(owner)
    }

    /// Create an invitation as the owner does.
    pub fn invite(&self, owner: &mut Friend, role: Role, uses: u8) -> Outcome<Invite> {
        let known: BTreeSet<_> = ids(owner);
        owner.seat.manage(&Request::Invite {
            role,
            hours: 1,
            uses,
        });
        wait("an invitation", &mut [owner], |f| ids(f[0]) != known)?;
        let mut new = owner.seat.invitations().iter();
        let new = new
            .find(|i| !known.contains(&i.key.id))
            .ok_or("invitation")?;
        Ok(Invite {
            address: self.address.clone(),
            key: new.key.clone(),
        })
    }

    /// Someone enters with an invitation.
    pub fn join(&mut self, invite: &Invite, name: &str) -> Outcome<Friend> {
        let ticket = Ticket::new(invite.clone(), name.into()).ok_or("random")?;
        let folder = self.seat_folder();
        let mut friend = Friend::enter(ticket, folder)?;
        wait("a friend to enter", &mut [&mut friend], |f| f[0].live())?;
        Ok(friend)
    }

    /// Invite and enter in one step.
    pub fn friend(&mut self, owner: &mut Friend, role: Role, name: &str) -> Outcome<Friend> {
        let invite = self.invite(owner, role, 1)?;
        self.join(&invite, name)
    }
}

fn ids(friend: &Friend) -> BTreeSet<[u8; 16]> {
    let invitations = friend.seat.invitations().iter();
    invitations.map(|i| i.key.id).collect()
}

/// One person with their own copy of the project.
pub struct Friend {
    pub seat: Seat,
    pub project: ProjectSnapshot,
    /// Everything the editor would have reacted to.
    pub news: Vec<News>,
    pub folder: PathBuf,
}

impl Friend {
    pub fn enter(ticket: Ticket, folder: PathBuf) -> Outcome<Self> {
        let mut project = ProjectSnapshot::default();
        let seat = Seat::enter(ticket, folder.clone(), &mut project)?;
        Ok(Self {
            seat,
            project,
            news: vec![],
            folder,
        })
    }

    /// One frame of the editor.
    pub fn frame(&mut self) {
        if let Err(why) = self.seat.push(&mut self.project) {
            // The tests that expect this look at the project instead.
            eprintln!("edit taken back: {why:?}");
        }
        while let Some(news) = self.seat.pull(&mut self.project) {
            self.news.push(news);
        }
    }

    pub fn live(&self) -> bool {
        self.seat.phase() == Phase::Live
    }

    /// Everything of this person arrived at the room.
    pub fn settled(&self) -> bool {
        self.live() && self.seat.waiting() == 0
    }

    /// Edit the open scene and tell the room.
    pub fn edit(&mut self, op: SceneOp) -> Outcome {
        self.project.edit(&[op])?;
        if let Err(why) = self.seat.push(&mut self.project) {
            return Err(format!("{why:?}").into());
        }
        Ok(())
    }

    pub fn paint(&mut self, entity: EntityUid, color: [f32; 3]) -> Outcome {
        self.edit(SceneOp::SetMaterial { entity, color })
    }

    pub fn shift(&mut self, entity: EntityUid, x: f32) -> Outcome {
        let mut transform = self.object(entity)?.transform;
        transform.translation[0] = x;
        self.edit(SceneOp::UpdateTransform { entity, transform })
    }

    pub fn object(&self, id: EntityUid) -> Outcome<&SceneEntity> {
        let object = self.project.entities().get(&id);
        object.ok_or_else(|| "the object is missing".into())
    }

    pub fn person(&self, name: &str) -> Outcome<&Person> {
        let mut people = self.seat.people().iter();
        people
            .find(|p| p.name == name)
            .ok_or_else(|| "nobody has this name".into())
    }

    /// Leave for good and come back later with the returned ticket.
    pub fn leave(self) -> (Ticket, PathBuf) {
        (self.seat.leave(), self.folder)
    }
}

/// Run everybody's frames until something is true.
pub fn wait(
    what: &str,
    people: &mut [&mut Friend],
    done: impl Fn(&[&mut Friend]) -> bool,
) -> Outcome {
    let end = Instant::now() + PATIENCE;
    loop {
        for person in people.iter_mut() {
            person.frame();
        }
        if done(people) {
            return Ok(());
        }
        if Instant::now() > end {
            let phases: Vec<_> = people.iter().map(|p| p.seat.phase()).collect();
            return Err(format!("waited too long for {what}: {phases:?}").into());
        }
        thread::sleep(Duration::from_millis(2));
    }
}

/// Wait until every edit arrived everywhere, and check that all copies are the same.
pub fn agree(people: &mut [&mut Friend]) -> Outcome<[u8; 32]> {
    wait("all copies to agree", people, |people| {
        let sums: BTreeSet<_> = people.iter().map(|p| digest(&p.project)).collect();
        sums.len() == 1 && people.iter().all(|p| p.settled())
    })?;
    Ok(digest(&people[0].project))
}

/// Network between a person and the room that can be slow, broken or gone.
pub struct Network {
    pub port: u16,
    state: Arc<Weather>,
}

#[derive(Default)]
struct Weather {
    /// Delay of every piece in milliseconds.
    delay: AtomicU64,
    /// Largest random addition to the delay.
    jitter: AtomicU64,
    /// Largest piece that travels at once. Zero means no limit.
    piece: AtomicU64,
    /// Refuse new connections.
    down: AtomicBool,
    /// Stop passing data on without closing anything.
    frozen: AtomicBool,
    /// Bytes that may still pass before the connection breaks. Zero means no limit.
    budget: AtomicU64,
    open: Mutex<Vec<TcpStream>>,
    end: AtomicBool,
    seed: AtomicU64,
}

impl Weather {
    fn random(&self, below: u64) -> u64 {
        let mut x = self
            .seed
            .fetch_add(0x9e37_79b9_7f4a_7c15, Ordering::Relaxed);
        x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        if below == 0 {
            0
        } else {
            (x ^ (x >> 31)) % below
        }
    }
    fn streams(&self) -> std::sync::MutexGuard<'_, Vec<TcpStream>> {
        self.open.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Network {
    /// Pass connections on to a port of this computer.
    pub fn to(port: u16) -> Outcome<Self> {
        let listener = TcpListener::bind(local(0))?;
        let own = listener.local_addr()?.port();
        let state = Arc::new(Weather::default());
        let weather = state.clone();
        thread::spawn(move || {
            for visitor in listener.incoming() {
                if weather.end.load(Ordering::Relaxed) {
                    return;
                }
                let Ok(visitor) = visitor else { continue };
                if weather.down.load(Ordering::Relaxed) {
                    continue;
                }
                let Ok(room) = TcpStream::connect(local(port)) else {
                    continue;
                };
                let _ = (visitor.set_nodelay(true), room.set_nodelay(true));
                let copies = (visitor.try_clone(), room.try_clone());
                let (Ok(visitor2), Ok(room2)) = copies else {
                    continue;
                };
                for stream in [&visitor, &room] {
                    if let Ok(stream) = stream.try_clone() {
                        weather.streams().push(stream);
                    }
                }
                let (a, b) = (weather.clone(), weather.clone());
                thread::spawn(move || pass(&a, visitor, room));
                thread::spawn(move || pass(&b, room2, visitor2));
            }
        });
        Ok(Self { port: own, state })
    }

    /// Delay every piece, and add up to `jitter` more.
    pub fn slow(&self, delay: u64, jitter: u64) {
        self.state.delay.store(delay, Ordering::Relaxed);
        self.state.jitter.store(jitter, Ordering::Relaxed);
    }
    /// Cut the data into small random pieces.
    pub fn chop(&self, piece: u64) {
        self.state.piece.store(piece, Ordering::Relaxed);
    }
    /// Break all connections now.
    pub fn cut(&self) {
        for stream in self.state.streams().drain(..) {
            let _ = stream.shutdown(Shutdown::Both);
        }
    }
    /// Break all connections and refuse new ones, or let them through again.
    pub fn down(&self, down: bool) {
        self.state.down.store(down, Ordering::Relaxed);
        if down {
            self.cut();
        }
    }
    /// Stop or continue passing data on without closing anything.
    pub fn freeze(&self, frozen: bool) {
        self.state.frozen.store(frozen, Ordering::Relaxed);
    }
    /// Break the connection after this many more bytes, in the middle of a message.
    pub fn break_after(&self, bytes: u64) {
        self.state.budget.store(bytes, Ordering::Relaxed);
    }
}

impl Drop for Network {
    fn drop(&mut self) {
        self.state.end.store(true, Ordering::Relaxed);
        self.cut();
        let _ = TcpStream::connect(local(self.port));
    }
}

fn pass(weather: &Weather, mut from: TcpStream, mut to: TcpStream) {
    let mut buffer = vec![0; 64 << 10];
    'open: while let Ok(n @ 1..) = from.read(&mut buffer) {
        let mut data = &buffer[..n];
        while !data.is_empty() {
            while weather.frozen.load(Ordering::Relaxed) {
                thread::sleep(Duration::from_millis(5));
            }
            let limit = weather.piece.load(Ordering::Relaxed);
            let size = if limit == 0 {
                data.len()
            } else {
                (1 + weather.random(limit) as usize).min(data.len())
            };
            let wait = weather.delay.load(Ordering::Relaxed)
                + weather.random(weather.jitter.load(Ordering::Relaxed));
            if wait > 0 {
                thread::sleep(Duration::from_millis(wait));
            }
            let budget = weather.budget.load(Ordering::Relaxed);
            let size = if budget > 0 {
                size.min(budget as usize)
            } else {
                size
            };
            if to.write_all(&data[..size]).is_err() {
                break 'open;
            }
            data = &data[size..];
            if budget > 0 {
                let left = budget - size as u64;
                weather.budget.store(left, Ordering::Relaxed);
                if left == 0 {
                    break 'open;
                }
            }
        }
    }
    let _ = (from.shutdown(Shutdown::Both), to.shutdown(Shutdown::Both));
}

/// One of the JSON files in the folder of a room.
pub fn saved(folder: &Path, name: &str) -> Outcome<Value> {
    let data = std::fs::read(folder.join(name)).map_err(|e| format!("{name}: {e}"))?;
    Ok(serde_json::from_slice(&data)?)
}

/// Files with a readable name somewhere below a folder.
pub fn all_bytes(folder: &Path) -> Outcome<Vec<(PathBuf, Vec<u8>)>> {
    let mut out = vec![];
    for entry in std::fs::read_dir(folder)? {
        let path = entry?.path();
        if path.is_dir() {
            out.extend(all_bytes(&path)?);
        } else if let Ok(data) = std::fs::read(&path) {
            out.push((path, data));
        }
    }
    Ok(out)
}
