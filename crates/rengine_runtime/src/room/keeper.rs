//! Slow work for rooms, one step after the other on a thread of its own. The editor never
//! waits for a disk or the network, and a room is closed and stored before it opens again.

use std::{
    collections::BTreeSet,
    io::ErrorKind,
    net::{Ipv4Addr, SocketAddr, TcpStream},
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, TryRecvError},
    },
    thread::JoinHandle,
    time::Duration,
};

use rengine_collab::{
    link::{Address, Invite},
    seat::{Seat, Ticket},
};
use rengine_core::ProjectSnapshot;
use rengine_server::{Host, RoomError, Setup};
use uuid::Uuid;

use super::saved::{Index, Listen, Place, keep_index};

/// Ports tried after the wanted one.
const PORTS: u16 = 8;

const UNSAVED: &str = "Could not store the room. Check the free space and permissions.";
const REMAINS: &str = "Could not delete all files of the room.";
const LOST: &str = "Could not read the saved room. Ask the owner for a new invitation.";
const FOREIGN: &str = "This invitation leads to another computer than before. Ask the owner of the room, or forget the room first.";
pub(super) const NO_START: &str = "Could not start the connection to the room.";

/// One step.
pub(super) enum Job {
    /// Write the list of rooms. The second part names those that this window changed.
    Index(PathBuf, Box<(Index, BTreeSet<Uuid>)>),
    /// Write the way back to a room.
    Ticket(Place, Box<Ticket>),
    /// Note what the room knows about the local file.
    Base(Place, Box<ProjectSnapshot>),
    /// Get ready to enter a room.
    Open {
        id: Uuid,
        place: Place,
        start: Box<Start>,
        /// Nobody waits for the room anymore.
        cancelled: Arc<AtomicBool>,
    },
    /// Leave a room.
    Part(Box<Leaving>),
    /// Delete the keys and files of a room.
    Forget(Place),
}

/// Outcome of a step.
pub(super) enum Done {
    /// The connection to a room starts, or the reason why it cannot.
    Opened(Uuid, Result<Box<Opened>, String>),
    /// Nobody waited for the room anymore.
    Cancelled,
    /// Written or deleted, or the reason why not.
    Finished(Option<String>),
}

/// How to enter a room.
pub(super) enum Start {
    /// With an invitation, for the first time.
    Join(Ticket),
    /// As its owner, after making it.
    Share(Setup, Listen),
    /// Once more.
    Back {
        /// Address of a room that runs on this computer.
        listen: Option<Listen>,
        /// Newer invitation and present name of a guest.
        invite: Option<(Invite, String)>,
    },
}

/// A visit that begins.
pub(super) struct Opened {
    pub seat: Seat,
    /// Project of the room until the editor shows it.
    pub scratch: ProjectSnapshot,
    /// The room itself, when it runs in this editor.
    pub host: Option<Host>,
    pub listen: Option<Listen>,
    /// Local file as it was when it last matched the room.
    pub base: Option<ProjectSnapshot>,
    /// The room had to take another port than before.
    pub moved: bool,
}

/// A visit that ends.
pub(super) struct Leaving {
    pub place: Place,
    pub seat: Seat,
    pub host: Option<Host>,
    /// Nobody can come back, so nothing of the room stays on this computer.
    pub forget: bool,
}

impl Leaving {
    /// Give everything that is still on its way a moment, then store or delete the rest.
    fn carry_out(self) -> Option<String> {
        let ticket = self.seat.leave();
        let closed = self.host.map_or(Ok(()), Host::close);
        if self.forget {
            return (!self.place.remove()).then(|| REMAINS.into());
        }
        let stored = self.place.keep_ticket(&ticket);
        closed
            .err()
            .map(hosting)
            .or_else(|| (!stored).then(|| UNSAVED.into()))
    }
}

/// Something on this computer already uses the port. A listener on all addresses would not
/// notice another one on the loopback address, so ask by connecting.
fn occupied(port: u16) -> bool {
    let target = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    TcpStream::connect_timeout(&target, Duration::from_millis(120)).is_ok()
}

/// The address cannot be used, but the next port may be free.
fn taken(error: &std::io::Error) -> bool {
    matches!(
        error.kind(),
        ErrorKind::AddrInUse | ErrorKind::PermissionDenied
    )
}

/// Run a room on this computer, if possible on the port that the links contain.
fn host(place: &Place, mut listen: Listen) -> Result<(Host, Listen), RoomError> {
    let ip = if listen.network {
        Ipv4Addr::UNSPECIFIED
    } else {
        Ipv4Addr::LOCALHOST
    };
    let mut last = std::io::Error::from(ErrorKind::AddrInUse);
    for port in listen.port..=listen.port.saturating_add(PORTS - 1) {
        if occupied(port) {
            continue;
        }
        match Host::start(&place.room(), SocketAddr::from((ip, port))) {
            Ok(host) => {
                listen.port = host.address().port();
                return Ok((host, listen));
            }
            Err(RoomError::Io(error)) if taken(&error) => last = error,
            Err(error) => return Err(error),
        }
    }
    Err(last.into())
}

fn hosting(error: RoomError) -> String {
    match error {
        RoomError::Io(error) if taken(&error) => "This port is in use. Choose another port.".into(),
        RoomError::Io(_) => UNSAVED.into(),
        error => error.to_string(),
    }
}

fn open(place: &Place, start: Start) -> Result<Opened, String> {
    let (mut base, mut moved) = (None, false);
    let (ticket, hosted) = match start {
        Start::Join(ticket) => (ticket, None),
        Start::Share(setup, listen) => {
            let room = setup.id;
            let (key, name) = (setup.key.clone(), setup.owner.clone());
            let (title, project) = (setup.name.clone(), setup.project.clone());
            let identity = rengine_server::create(&place.room(), setup).map_err(hosting)?;
            let (host, listen) = host(place, listen).map_err(hosting)?;
            let address = Address {
                room,
                identity,
                hosts: vec![Ipv4Addr::LOCALHOST.to_string()],
                port: listen.port,
            };
            let ticket = Ticket::owner(address, key, name, title, project);
            (ticket, Some((host, listen)))
        }
        Start::Back { listen, invite } => {
            let mut ticket = match (place.ticket(), invite) {
                (Some(ticket), None) => ticket,
                (Some(mut ticket), Some((invite, name))) => {
                    // Whoever answers gets the own key. The number of a room is no secret, so only
                    // the computer that had the room before may be behind a new link.
                    if invite.address.identity != ticket.address.identity {
                        return Err(FOREIGN.into());
                    }
                    // Someone who was here before keeps their place. The new link only opens
                    // the door again when the own key does not.
                    ticket.address = invite.address;
                    ticket.keys.truncate(1);
                    ticket.keys.push(invite.key);
                    ticket.name = name;
                    ticket
                }
                (None, Some((invite, name))) => {
                    Ticket::new(invite, name).ok_or_else(|| hosting(RoomError::Random))?
                }
                (None, None) => return Err(LOST.into()),
            };
            base = place.base();
            let hosted = match listen {
                Some(listen) => Some(host(place, listen).map_err(hosting)?),
                None => None,
            };
            if let Some((_, listen)) = &hosted {
                moved = ticket.address.port != listen.port;
                ticket.address.port = listen.port;
            }
            (ticket, hosted)
        }
    };
    let (host, listen) = hosted.unzip();
    let mut scratch = ProjectSnapshot::default();
    let seat = Seat::enter(ticket, place.files(), &mut scratch).map_err(|_| NO_START)?;
    Ok(Opened {
        seat,
        scratch,
        host,
        listen,
        base,
        moved,
    })
}

fn work(job: Job) -> Done {
    let stored = |stored: bool| Done::Finished((!stored).then(|| UNSAVED.into()));
    match job {
        Job::Index(path, list) => stored(keep_index(&path, list.0, &list.1)),
        Job::Ticket(place, ticket) => stored(place.keep_ticket(&ticket)),
        Job::Base(place, project) => stored(place.keep_base(&project)),
        Job::Part(leaving) => Done::Finished(leaving.carry_out()),
        Job::Forget(place) => Done::Finished((!place.remove()).then(|| REMAINS.into())),
        Job::Open {
            id,
            place,
            start,
            cancelled,
        } => {
            let cancelled = || cancelled.load(Ordering::Acquire);
            if cancelled() {
                return Done::Cancelled;
            }
            let fresh = !matches!(*start, Start::Back { .. });
            match open(&place, *start) {
                Ok(opened) if cancelled() => {
                    Leaving {
                        place,
                        seat: opened.seat,
                        host: opened.host,
                        forget: fresh,
                    }
                    .carry_out();
                    Done::Cancelled
                }
                Ok(opened) => Done::Opened(id, Ok(Box::new(opened))),
                Err(why) => {
                    if fresh {
                        place.remove();
                    }
                    Done::Opened(id, Err(why))
                }
            }
        }
    }
}

struct Line {
    jobs: mpsc::Sender<Job>,
    done: mpsc::Receiver<Done>,
    thread: JoinHandle<()>,
}

impl Line {
    fn start() -> Self {
        let (jobs, work_list) = mpsc::channel::<Job>();
        let (results, done) = mpsc::channel();
        let thread = std::thread::spawn(move || {
            for job in work_list {
                // Without a reader the editor is closing, and the rest still has to be stored.
                let _ = results.send(work(job));
            }
        });
        Self { jobs, done, thread }
    }
}

/// Queue of slow work. Dropping it waits until everything is done.
#[derive(Default)]
pub(super) struct Keeper {
    line: Option<Line>,
    /// Steps without an outcome.
    open: usize,
}

impl Keeper {
    /// Do this after everything before it.
    pub fn send(&mut self, job: Job) {
        let line = self.line.get_or_insert_with(Line::start);
        self.open += usize::from(line.jobs.send(job).is_ok());
    }

    /// Something is not done yet.
    pub fn busy(&self) -> bool {
        self.open > 0
    }

    /// Next outcome, if there is one.
    pub fn poll(&mut self) -> Option<Done> {
        match self.line.as_ref()?.done.try_recv() {
            Ok(done) => {
                self.open -= 1;
                Some(done)
            }
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => self.end(),
        }
    }

    /// Next outcome, however long it takes. None when nothing is left.
    pub fn wait(&mut self) -> Option<Done> {
        let line = self.line.as_ref().filter(|_| self.open > 0)?;
        match line.done.recv() {
            Ok(done) => {
                self.open -= 1;
                Some(done)
            }
            Err(_) => self.end(),
        }
    }

    /// The worker is gone, and nothing more comes from it.
    fn end(&mut self) -> Option<Done> {
        self.line = None;
        self.open = 0;
        None
    }
}

impl Drop for Keeper {
    fn drop(&mut self) {
        if let Some(line) = self.line.take() {
            drop(line.jobs);
            let _ = line.thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    type Test = Result<(), Box<dyn std::error::Error>>;

    fn sharing(name: &str) -> Result<Setup, &'static str> {
        Ok(Setup {
            id: uuid::Uuid::new_v4(),
            name: name.into(),
            project: ProjectSnapshot::default(),
            flames: vec![],
            owner: "Samet".into(),
            key: rengine_collab::message::Key::generate().ok_or("random")?,
            files: vec![],
        })
    }

    #[test]
    fn a_room_takes_the_next_port_when_something_else_uses_its_own() -> Test {
        let dir = tempfile::tempdir()?;
        let other = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let port = other.local_addr()?.port();
        let place = Place::below(dir.path(), "a");
        let listen = Listen {
            port,
            ..Listen::default()
        };
        let opened = open(&place, Start::Share(sharing("Camp")?, listen))?;
        let used = opened.listen.as_ref().map(|listen| listen.port);
        assert!(used.is_some_and(|used| used > port && used < port + PORTS));
        assert_eq!(Some(opened.seat.ticket().address.port), used);
        let leaving = Leaving {
            place: place.clone(),
            seat: opened.seat,
            host: opened.host,
            forget: false,
        };
        assert_eq!(leaving.carry_out(), None);
        assert!(place.ticket().is_some());
        // The last port of all has no next one.
        let end = Listen {
            port: u16::MAX,
            ..Listen::default()
        };
        assert!(host(&Place::below(dir.path(), "none"), end).is_err());
        Ok(())
    }

    #[test]
    fn a_room_that_nobody_waits_for_leaves_nothing_behind() -> Test {
        let dir = tempfile::tempdir()?;
        let place = Place::below(dir.path(), "a");
        let mut keeper = Keeper::default();
        assert!(!keeper.busy() && keeper.wait().is_none());
        let job = |start, cancelled| Job::Open {
            id: Uuid::nil(),
            place: place.clone(),
            start: Box::new(start),
            cancelled: Arc::new(AtomicBool::new(cancelled)),
        };
        let start = Start::Share(sharing("Camp")?, Listen::default());
        keeper.send(job(start, true));
        assert!(keeper.busy());
        assert!(matches!(keeper.wait(), Some(Done::Cancelled)));
        assert!(!keeper.busy() && !place.folder.exists());
        // A room without a saved way back does not open.
        let lost = Start::Back {
            listen: None,
            invite: None,
        };
        keeper.send(job(lost, false));
        let Some(Done::Opened(_, Err(why))) = keeper.wait() else {
            return Err("a room without a ticket opened".into());
        };
        assert_eq!(why, LOST);
        Ok(())
    }

    #[test]
    fn everything_is_stored_before_the_editor_ends() -> Test {
        let dir = tempfile::tempdir()?;
        let place = Place::below(dir.path(), "a");
        let mut keeper = Keeper::default();
        for _ in 0..20 {
            keeper.send(Job::Base(place.clone(), Box::default()));
        }
        drop(keeper);
        assert!(place.base().is_some());
        // A file in the way of the folder is a problem that the person hears about.
        let blocked = Place::below(&place.folder.join("base.json"), "b");
        let mut keeper = Keeper::default();
        keeper.send(Job::Base(blocked, Box::default()));
        assert!(matches!(keeper.wait(), Some(Done::Finished(Some(why))) if why == UNSAVED));
        Ok(())
    }
}
