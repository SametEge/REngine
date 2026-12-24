//! Shared editing in this editor. One place per frame exchanges edits with the room, so every
//! way to edit takes part without knowing about it: panels, viewport, imports and approved
//! AI proposals.

use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    net::{Ipv4Addr, UdpSocket},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use rengine_collab::{
    change::{Change, Clash, Conflict, Edit, Policy, Refusal, Target, diff, resolve, write},
    client::{End, Transfer},
    link::{Address, Invite, valid_host},
    message::{Denial, Key, MAX_MOVING, MAX_SELECTION, Presence, Request, Role, label},
    seat::{Blocked, News, Phase, Seat, Ticket},
};
use rengine_core::{EntityUid, ProjectSnapshot, SceneCommand, SceneEntity, SceneOp, Transform};
use rengine_game::{View as Eye, project::SCENE};
use rengine_server::{Host, RoomError, Setup};
use rengine_ui::{
    Action, Notice,
    hub::Screen,
    room::{Activity, AiStage, Card, Command, Known, Link, Member, Recent, Status, What, Why},
};
use uuid::Uuid;

use crate::{EditorSession, export::RUNNING};

mod files;
mod keeper;
mod motion;
mod saved;
mod scene;
mod sync;
#[cfg(test)]
mod tests;
mod view;
mod visit;

use files::Exchange;
use keeper::{Done, Job, Leaving, Opened, Start};
use motion::Motion;
use saved::{Listen, Place, Row, Saver, Shelf, free_folder};

/// Pause between two own pictures for the others.
const PICTURE: Duration = Duration::from_millis(50);
/// An edit counts as current work for this long.
const FRESH: Duration = Duration::from_secs(3);
/// Entries in the list of latest changes.
const RECENT: usize = 60;
/// Characters in a display name.
const NAME: usize = 24;

const BUSY: &str = "Stop Play or finish the current request first.";
/// Answer to an edit of someone who may only watch.
pub(super) const VIEWER: &str =
    "You can only look around in this room. Ask the owner for permission to edit.";

/// Actions that never change the project for the others.
pub(super) fn harmless(action: &Action) -> bool {
    use Action::{Attach, CancelImport, Copy, Scene};
    matches!(
        action,
        Attach(_) | CancelImport | Copy(_) | Scene(SceneCommand::Open(_))
    )
}

/// What to do as soon as the open project is out of the way.
enum Wish {
    Join(Box<Ticket>),
    /// Go back to a room, maybe with a newer invitation and name.
    Return(Uuid, Option<(Invite, String)>),
}

/// A room that gets ready on the worker.
struct Opening {
    id: Uuid,
    title: String,
    hosting: bool,
    /// Open project that belongs to the room. None until a guest has one.
    folder: Option<PathBuf>,
    /// Part of it that the room knows.
    base: Option<ProjectSnapshot>,
    /// Nobody waits for the room anymore.
    cancelled: Arc<AtomicBool>,
}

/// One edit in the list of latest changes.
struct Entry {
    who: Uuid,
    what: What,
    name: String,
    /// Nothing else has a name of its own, so the name stands for all of it.
    alone: bool,
    count: usize,
    at: Instant,
    targets: BTreeSet<Target>,
}

/// Own AI proposal that waits for approval.
struct Proposal {
    id: Uuid,
    /// Difference to the project at the moment the proposal was made.
    changes: Vec<Change>,
    /// The others see it.
    sent: bool,
}

struct Visit {
    id: Uuid,
    seat: Seat,
    /// The room itself, when it runs in this editor.
    host: Option<Host>,
    listen: Option<Listen>,
    place: Place,
    /// Local copy of the project. None until the first live moment makes one.
    folder: Option<PathBuf>,
    /// Part of the open project that the room knows, to find work done without the room.
    base: Option<ProjectSnapshot>,
    /// The editor shows the project of the room.
    entered: bool,
    /// Project of the room until the editor shows it.
    scratch: ProjectSnapshot,
    /// The question about unsaved work in another project was shown.
    asked: bool,
    /// Work done without the room. It joins when nobody holds one of its objects.
    offline: Vec<Change>,
    /// Revision after the last exchange, and after the last own edit.
    synced: u64,
    mine: u64,
    /// Revision at which others last changed an object, a file or the sun.
    touched: BTreeMap<EntityUid, u64>,
    sun: u64,
    exchange: Exchange,
    motion: Motion,
    saver: Saver,
    refused: VecDeque<(Edit, Vec<Conflict>)>,
    recent: VecDeque<Entry>,
    /// People who are connected, to announce arrivals.
    present: BTreeSet<Uuid>,
    follow: Option<Uuid>,
    /// Camera after the last automatic step. Any other view comes from the person.
    camera: Option<Eye>,
    peek: Option<Uuid>,
    picture: Option<(Instant, Presence)>,
    edited: Option<Instant>,
    /// Object that the running AI request is about. None while none runs.
    subject: Option<Option<String>>,
    proposal: Option<Proposal>,
}

/// Room of the open project, and the way back to others.
#[derive(Default)]
pub(super) struct Room {
    shelf: Shelf,
    opening: Option<Opening>,
    visit: Option<Visit>,
    /// Room the open project left, and the project at that moment.
    left: Option<(Uuid, ProjectSnapshot)>,
    /// Room of this computer that the worker still closes.
    closing: Option<Uuid>,
    wish: Option<Wish>,
    notice: Option<Notice>,
    address: Option<String>,
    /// Pointer above the scene image in the last frame.
    pointer: Option<(egui::Rect, egui::Pos2)>,
    /// The last attempt to store something failed, and the person knows.
    unsaved: bool,
}

impl Room {
    pub fn open(root: &Path) -> Self {
        let mut room = Self::default();
        room.shelf = Shelf::open(root);
        room.address = local_address();
        room
    }

    fn entered(&self) -> Option<&Visit> {
        self.visit.as_ref().filter(|visit| visit.entered)
    }

    fn entered_mut(&mut self) -> Option<&mut Visit> {
        self.visit.as_mut().filter(|visit| visit.entered)
    }

    /// The open project belongs to a room right now.
    pub fn shared(&self) -> bool {
        self.entered().is_some()
    }

    /// News can arrive at any time.
    pub fn active(&self) -> bool {
        self.visit.is_some() || self.opening.is_some() || self.shelf.busy()
    }

    /// Something of someone else moves on the screen.
    pub fn lively(&self) -> bool {
        self.entered().is_some_and(|visit| {
            let recent = |at: Instant| at.elapsed() < Duration::from_millis(400);
            visit.motion.busy() || visit.seat.seen().values().any(|seen| recent(seen.at))
        })
    }

    /// This person can look around but not change anything.
    pub fn view_only(&self) -> bool {
        self.entered()
            .is_some_and(|visit| visit.seat.role() < Role::Editor)
    }

    /// Someone else works in a room that ends with this editor.
    pub fn guests(&self) -> bool {
        self.entered().is_some_and(|visit| {
            let me = visit.seat.me();
            visit.host.is_some() && visit.seat.people().iter().any(|p| p.online && p.id != me)
        })
    }

    /// Undo of this person or an edit that waits for a decision could need the file again.
    pub fn references(&self, id: EntityUid) -> bool {
        self.entered().is_some_and(|visit| {
            let refused = visit.refused.iter().flat_map(|(edit, _)| &edit.changes);
            let mut open = refused.chain(&visit.offline);
            visit.seat.past().references(id) || open.any(|change| needs(change, id))
        })
    }

    /// The file is on its way from the room.
    pub fn expects(&self, id: EntityUid) -> bool {
        self.entered()
            .is_some_and(|visit| visit.exchange.missing.contains(&id))
    }

    /// Undo and redo of this person in the room.
    pub fn history(&self) -> Option<[bool; 2]> {
        self.entered().map(|visit| visit.seat.past().available())
    }

    /// An edit still waits for the choice between two versions of the same object.
    pub fn asks(&self, edit: Uuid) -> bool {
        self.entered()
            .is_some_and(|visit| visit.refused.iter().any(|(open, _)| open.id == edit))
    }

    /// Revision from which work continues that started at `base`. Edits of others in the
    /// meantime do not make it outdated.
    pub fn rebased(&self, base: u64, now: u64) -> Option<u64> {
        let foreign = self.entered().is_some_and(|visit| base >= visit.mine);
        (base == now || foreign).then_some(now)
    }

    /// Others changed something since `base` that these operations would change too.
    pub fn overtaken(&self, base: u64, ops: &[SceneOp]) -> bool {
        let Some(visit) = self.entered() else {
            return false;
        };
        ops.iter().any(|op| {
            let id = match op {
                SceneOp::SetLighting { .. } => return visit.sun > base,
                SceneOp::Resource { id, .. } => id,
                SceneOp::Replace { entity, .. }
                | SceneOp::SetMaterial { entity, .. }
                | SceneOp::SetPickup { entity, .. }
                | SceneOp::UpdateTransform { entity, .. }
                | SceneOp::DeleteEntity { entity } => entity,
                SceneOp::SpawnEntity { .. } | SceneOp::Scene { .. } => return false,
            };
            visit.touched.get(id).is_some_and(|at| *at > base)
        })
    }

    /// Poses of objects that move because of others.
    pub fn poses(&self, project: &ProjectSnapshot) -> BTreeMap<EntityUid, Transform> {
        let place = |id| project.entities().get(&id).map(|d| d.transform);
        self.entered()
            .map(|visit| visit.motion.poses(project.active_scene(), place))
            .unwrap_or_default()
    }

    /// The local file was written.
    pub fn saved(&mut self, project: &ProjectSnapshot) {
        let (id, known) = match (self.entered(), &self.left) {
            (Some(visit), _) => (visit.id, project),
            (None, Some((id, known))) => (*id, known),
            (None, None) => return,
        };
        let known = Box::new(known.clone());
        self.shelf.send(Job::Base(self.shelf.place(id), known));
    }

    /// Work done without the room is not part of the project yet.
    fn merging(&self) -> bool {
        self.entered()
            .is_some_and(|visit| !visit.offline.is_empty())
    }

    /// The local file must stay as it is while it is the only place with such work.
    pub fn can_save(&self) -> Result<(), &'static str> {
        if self.merging() {
            return Err(
                "Your changes from outside the room are not in it yet. Save again in a moment.",
            );
        }
        Ok(())
    }

    /// Another project is open now.
    pub fn moved(&mut self) {
        self.left = None;
    }
}

fn needs(change: &Change, id: EntityUid) -> bool {
    use rengine_core::Shape::Mesh;
    match change {
        Change::Object { after, .. } => after.as_deref().is_some_and(|d| d.shape == Mesh(id)),
        Change::Resource { after, .. } => after.as_ref().is_some_and(|r| r.source == id),
        _ => false,
    }
}

impl Room {
    /// End a visit and keep the way back. Everything that is still on its way gets a moment
    /// on the worker, so the editor continues at once.
    fn part(&mut self, visit: Visit) {
        self.quit(visit.id, visit.seat, visit.host);
    }

    fn quit(&mut self, id: Uuid, seat: Seat, host: Option<Host>) {
        let place = self.shelf.place(id);
        let ticket = seat.ticket();
        let (role, waiting) = (ticket.role, ticket.replica.waiting());
        // Nobody was in the room, so there is nothing to come back to.
        let forget = !self.shelf.left(id, role, waiting);
        if host.is_some() {
            self.closing = Some(id);
        }
        self.shelf.send(Job::Part(Box::new(Leaving {
            place,
            seat,
            host,
            forget,
        })));
    }
}

impl Drop for Room {
    /// The shelf waits for the worker afterwards.
    fn drop(&mut self) {
        if let Some(opening) = self.opening.take() {
            opening.cancelled.store(true, Ordering::Release);
            while let Some(done) = self.shelf.wait() {
                if let Done::Opened(id, Ok(opened)) = done {
                    self.quit(id, opened.seat, opened.host);
                }
            }
        }
        if let Some(visit) = self.visit.take() {
            self.part(visit);
        }
    }
}

/// Address of this computer in its own network. Choosing a target for a datagram looks up
/// the route and sends nothing.
fn local_address() -> Option<String> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).ok()?;
    let ip = socket.local_addr().ok()?.ip();
    (!ip.is_loopback() && !ip.is_unspecified()).then(|| ip.to_string())
}

/// Why the visit is over.
fn reason(end: End) -> String {
    match end {
        End::Denied(Denial::Expired) => "This invitation is too old. Ask for a new link.",
        End::Denied(Denial::Used) => "This invitation was used already. Ask for a new link.",
        End::Denied(Denial::Revoked) => "The owner withdrew this invitation.",
        End::Denied(Denial::Removed) => "The owner removed you from this room.",
        End::Denied(Denial::Full) => "The room is full.",
        End::Denied(Denial::Closed) => {
            "The owner closed the room. The project stays open on this computer."
        }
        End::Denied(Denial::Replaced) => "You entered this room from another window.",
        End::Denied(Denial::Rejected) => "The room did not accept the data of this editor.",
        End::Denied(Denial::Slow) => "The connection was too slow for this room.",
        End::Wire(error) => return error.to_string(),
    }
    .into()
}

/// Last part of a name like "Camp / Tent".
fn leaf(name: &str) -> String {
    name.rsplit(" / ").next().unwrap_or(name).to_owned()
}

fn entry(who: Uuid, changes: &[Change]) -> Option<Entry> {
    let mut found: Vec<(What, String)> = vec![];
    let mut inner = BTreeSet::new();
    for change in changes {
        if let Change::Object { id, .. } = change {
            inner.insert(*id);
        }
    }
    for change in changes {
        found.push(match change {
            Change::Scene { name, .. } => (What::Scene, name.clone()),
            Change::Object { before, after, .. } => {
                let data = after.as_deref().or(before.as_deref())?;
                // A part of a new group is less telling than the group.
                let part = data.components.parent.is_some_and(|p| inner.contains(&p));
                let what = match (before.as_deref(), after.as_deref()) {
                    (None, _) => What::Added,
                    (_, None) => What::Deleted,
                    (Some(old), Some(new)) => {
                        let mut same = old.clone();
                        same.transform = new.transform;
                        if same == *new {
                            What::Moved
                        } else {
                            What::Changed
                        }
                    }
                };
                if part {
                    found.push((what, String::new()));
                    continue;
                }
                (what, leaf(&data.name))
            }
            Change::Light { scene, .. } => (What::Light, scene.clone()),
            Change::Resource { before, after, .. } => {
                (What::File, after.as_ref().or(before.as_ref())?.name.clone())
            }
            Change::Startup { after, .. } => (What::Settings, after.clone()),
            Change::Keys { .. } => (What::Settings, String::new()),
        });
    }
    let weight = |what: What| match what {
        What::Scene => 0,
        What::Added => 1,
        What::Deleted => 2,
        What::Changed => 3,
        What::Moved => 4,
        What::Light => 5,
        What::File => 6,
        What::Settings => 7,
    };
    let what = found.iter().map(|f| f.0).min_by_key(|w| weight(*w))?;
    let alike = || found.iter().filter(|f| f.0 == what);
    let name = alike().map(|f| &f.1).find(|name| !name.is_empty()).cloned();
    Some(Entry {
        who,
        what,
        name: name.unwrap_or_default(),
        alone: found.iter().filter(|f| !f.1.is_empty()).count() == 1,
        count: alike().count(),
        at: Instant::now(),
        targets: changes.iter().map(Change::target).collect(),
    })
}

/// Name of an item for a person.
fn title(target: &Target, edit: &[Change], project: &ProjectSnapshot) -> String {
    let changed = edit.iter().find(|change| change.target() == *target);
    match (target, changed) {
        (Target::Object(scene, id), changed) => {
            let now = project.objects_in(scene).and_then(|all| all.get(id));
            let old = match changed {
                Some(Change::Object { before, after, .. }) => {
                    before.as_deref().or(after.as_deref())
                }
                _ => None,
            };
            now.or(old).map(|d| leaf(&d.name)).unwrap_or_default()
        }
        (Target::Resource(id), changed) => {
            let old = match changed {
                Some(Change::Resource { before, after, .. }) => before.as_ref().or(after.as_ref()),
                _ => None,
            };
            let now = project.resources().get(id);
            now.or(old).map(|r| r.name.clone()).unwrap_or_default()
        }
        (Target::Scene(name) | Target::Light(name), _) => name.clone(),
        (Target::Startup | Target::Keys, _) => String::new(),
    }
}
