//! One person's place in a room: the connection, their copy of the project and what
//! everybody else does right now. The editor and the tests share this code.

use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    io,
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

use rengine_core::{EntityUid, ProjectSnapshot};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    change::{Change, Conflict, Edit, Policy, Refusal, diff, drawable, resolve, write},
    client::{Client, End, Signal, Transfer, Visit},
    depot::DepotError,
    link::{Address, Invite},
    message::{
        Checksum, Event, FileInfo, Hello, Invitation, Key, MAX_EDIT, MAX_HELD, MAX_PREVIEW,
        MAX_PREVIEW_BYTES, Person, Presence, Request, Role, subject,
    },
    past::Past,
    replica::{Replica, Step},
    wire::{WireError, encode},
};

/// Pause between two signs that objects are still held.
const RENEW: Duration = Duration::from_secs(1);
/// Copies that did not match in a row before the visit ends.
const MISMATCHES: u8 = 4;

/// Everything needed to come back to a room, including edits that did not arrive yet.
/// It contains the key of the person.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ticket {
    /// Room.
    pub address: Address,
    /// Own key, followed by the key of the invitation.
    pub keys: Vec<Key>,
    /// Own display name.
    pub name: String,
    /// Name of the project.
    pub title: String,
    /// Last known permissions, which also count without a connection.
    pub role: Role,
    /// Copy of the project.
    pub replica: Replica,
}

impl Ticket {
    /// Accept an invitation. None without a random source.
    pub fn new(invite: Invite, name: String) -> Option<Self> {
        Some(Self {
            address: invite.address,
            keys: vec![Key::generate()?, invite.key],
            name,
            title: String::new(),
            role: Role::Viewer,
            replica: Replica::empty(),
        })
    }

    /// Enter the room that was made from the own project.
    pub fn owner(
        address: Address,
        key: Key,
        name: String,
        title: String,
        project: ProjectSnapshot,
    ) -> Self {
        Self {
            address,
            keys: vec![key],
            name,
            title,
            role: Role::Owner,
            replica: Replica::new(project),
        }
    }
}

/// State of the connection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// First attempt, or everything is on its way.
    Connecting,
    /// Edits are answered.
    Live,
    /// The connection broke. Edits wait, and the next attempt follows by itself.
    Away(WireError),
    /// No further attempt.
    Ended(End),
    /// This copy does not follow the room, even after a fresh start.
    Mismatch,
}

/// Something the editor may want to show.
#[derive(Clone, Debug, PartialEq)]
pub enum News {
    /// The connection changed.
    Phase(Phase),
    /// The person entered and got the state of the room.
    Entered,
    /// People, roles or permissions changed.
    People,
    /// The project shows an edit of someone else.
    Changed {
        /// Author.
        by: Uuid,
        /// What is different now.
        changes: Vec<Change>,
    },
    /// The whole project may be different.
    Rebuilt,
    /// An own edit is gone again.
    Refused {
        /// Edit as it was made.
        edit: Edit,
        /// Reason.
        why: Refusal,
    },
    /// Someone else already moves one of the objects.
    HoldRefused {
        /// Person who holds it.
        by: Uuid,
    },
    /// Someone started or finished holding objects.
    Held,
    /// Someone shows or clears a proposal.
    Preview {
        /// Person.
        who: Uuid,
    },
    /// The room has another file.
    File(FileInfo),
    /// The room dropped files that nobody used. [`Seat::files`] is the new list.
    Files,
    /// A file is complete on this computer.
    Ready(Checksum),
    /// A file could not be stored on this computer, or the room no longer has it.
    NotReady(Checksum, DepotError),
    /// The room has a file of this computer.
    Delivered(FileInfo),
    /// The room has no space for a file of this computer.
    NoSpace(FileInfo),
}

/// Why a local edit was taken back at once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Blocked {
    /// Viewers cannot edit, and nobody can before the project of the room arrived.
    ReadOnly,
    /// Someone else moves this object right now.
    Held {
        /// Object in motion.
        object: EntityUid,
        /// Person who holds it.
        by: Uuid,
    },
    /// Too many edits wait for the connection.
    Full,
    /// The edit is too large for one message.
    TooLarge,
}

/// Newest picture of someone.
#[derive(Clone, Debug, PartialEq)]
pub struct Seen {
    /// Picture.
    pub presence: Presence,
    /// Arrival.
    pub at: Instant,
}

/// Running visit of a room.
pub struct Seat {
    ticket: Ticket,
    client: Client,
    phase: Phase,
    /// Project as the editor shows it, to notice what changed there.
    shown: ProjectSnapshot,
    revision: u64,
    /// The project has to be built again before the next frame.
    stale: bool,
    past: Past,
    people: Vec<Person>,
    seen: BTreeMap<Uuid, Seen>,
    held: BTreeMap<Uuid, BTreeSet<EntityUid>>,
    previews: BTreeMap<Uuid, Vec<Change>>,
    files: Vec<FileInfo>,
    invitations: Vec<Invitation>,
    flames: Vec<EntityUid>,
    open_previews: bool,
    /// Objects this person holds, and when the room heard about it.
    holding: BTreeSet<EntityUid>,
    renewed: Instant,
    /// Objects that someone else holds, so the request is not repeated in every frame.
    denied: BTreeSet<EntityUid>,
    previewing: bool,
    mismatches: u8,
    /// Ignore the rest of a connection that no longer fits this copy.
    deaf: bool,
    /// More news of the last message.
    news: VecDeque<News>,
}

/// Outcome of a step through the own history.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Undone {
    /// Changes that took effect.
    pub changes: Vec<Change>,
    /// Newer work of others that stays as it is.
    pub kept: Vec<Conflict>,
}

impl Seat {
    /// Enter a room, or come back to it. Shared files go to `folder`. The project shows the
    /// last known state from now on, and [`Self::pull`] keeps it up to date.
    pub fn enter(
        ticket: Ticket,
        folder: PathBuf,
        project: &mut ProjectSnapshot,
    ) -> io::Result<Self> {
        let visit = Visit {
            address: ticket.address.clone(),
            keys: ticket.keys.clone(),
            known: !ticket.replica.me.is_nil(),
        };
        let client = Client::start(visit, folder)?;
        let mut seat = Self {
            shown: ProjectSnapshot::default(),
            revision: 0,
            stale: false,
            ticket,
            client,
            phase: Phase::Connecting,
            past: Past::default(),
            people: vec![],
            seen: BTreeMap::new(),
            held: BTreeMap::new(),
            previews: BTreeMap::new(),
            files: vec![],
            invitations: vec![],
            flames: vec![],
            open_previews: false,
            holding: BTreeSet::new(),
            renewed: Instant::now(),
            denied: BTreeSet::new(),
            previewing: false,
            mismatches: 0,
            deaf: false,
            news: VecDeque::new(),
        };
        if seat.ticket.replica.filled() {
            seat.rebuild(project);
        } else {
            // Nothing local may reach the room before its own project arrived.
            seat.shown = project.clone();
            seat.revision = project.revision();
        }
        Ok(seat)
    }

    /// State of the connection.
    pub fn phase(&self) -> Phase {
        self.phase
    }
    /// State to save, so the visit can continue after a restart.
    pub fn ticket(&self) -> &Ticket {
        &self.ticket
    }
    /// Own identity in this room.
    pub fn me(&self) -> Uuid {
        self.ticket.replica.me
    }
    /// Own permissions. Someone who never entered is a viewer.
    pub fn role(&self) -> Role {
        self.ticket.role
    }
    /// Everyone who belongs to the room, present or not.
    pub fn people(&self) -> &[Person] {
        &self.people
    }
    /// One person.
    pub fn person(&self, id: Uuid) -> Option<&Person> {
        self.people.iter().find(|p| p.id == id)
    }
    /// What the others look at and do.
    pub fn seen(&self) -> &BTreeMap<Uuid, Seen> {
        &self.seen
    }
    /// Person other than this one who holds an object.
    pub fn holder(&self, object: EntityUid) -> Option<Uuid> {
        let mut others = self.held.iter();
        others
            .find(|(_, objects)| objects.contains(&object))
            .map(|(who, _)| *who)
    }
    /// Objects in the hands of others.
    pub fn held(&self) -> &BTreeMap<Uuid, BTreeSet<EntityUid>> {
        &self.held
    }
    /// Proposals of others that wait for the approval of their owner.
    pub fn previews(&self) -> &BTreeMap<Uuid, Vec<Change>> {
        &self.previews
    }
    /// Viewers see proposals too.
    pub fn open_previews(&self) -> bool {
        self.open_previews
    }
    /// Files that the room has.
    pub fn files(&self) -> &[FileInfo] {
        &self.files
    }
    /// Invitations. Empty for everyone but the owner.
    pub fn invitations(&self) -> &[Invitation] {
        &self.invitations
    }
    /// Objects that flicker like a camp fire.
    pub fn flames(&self) -> &[EntityUid] {
        &self.flames
    }
    /// Own edits without an answer.
    pub fn waiting(&self) -> usize {
        self.ticket.replica.waiting()
    }
    /// Time of the last round trip.
    pub fn latency(&self) -> Option<Duration> {
        self.client.latency()
    }
    /// Progress of all downloads.
    pub fn downloads(&self) -> Transfer {
        self.client.downloads()
    }
    /// Progress of all uploads.
    pub fn uploads(&self) -> Transfer {
        self.client.uploads()
    }
    /// Own history.
    pub fn past(&self) -> &Past {
        &self.past
    }

    /// Continue the visit in another project state, which is replaced by the one of the
    /// room. An editor uses this to connect before it opens the shared project.
    pub fn show(&mut self, project: &mut ProjectSnapshot) {
        self.rebuild(project);
    }

    fn rebuild(&mut self, project: &mut ProjectSnapshot) {
        let view = self.ticket.replica.view();
        // Only the revision could run out, and then nothing can be edited anymore anyway.
        let _ = project.adopt(view.clone());
        self.shown = view;
        self.revision = project.revision();
        self.stale = false;
    }

    fn revert(&mut self, project: &mut ProjectSnapshot) {
        let _ = project.adopt(self.shown.clone());
        self.revision = project.revision();
    }

    /// Why the room would not take these changes right now. Nothing is sent.
    pub fn refuses(&self, changes: &[Change]) -> Option<Blocked> {
        self.blocked(changes)
            .or_else(|| oversized(&Edit::new(changes.to_vec())))
    }

    /// Why these changes cannot be made right now.
    fn blocked(&self, changes: &[Change]) -> Option<Blocked> {
        // Nothing local may reach the room before its own project arrived.
        if self.role() < Role::Editor || !self.ticket.replica.filled() {
            return Some(Blocked::ReadOnly);
        }
        for change in changes {
            if let Change::Object { id, .. } = change
                && let Some(by) = self.holder(*id)
            {
                return Some(Blocked::Held { object: *id, by });
            }
        }
        self.ticket.replica.full().then_some(Blocked::Full)
    }

    /// Tell the room what changed in the editor since the last call. An edit that cannot be
    /// made disappears from the project again.
    pub fn push(&mut self, project: &mut ProjectSnapshot) -> Result<bool, Blocked> {
        if project.revision() == self.revision {
            return Ok(false);
        }
        let changes = diff(&self.shown, project);
        if changes.is_empty() {
            self.revision = project.revision();
            return Ok(false);
        }
        let edit = Edit::new(changes);
        if let Some(why) = self.blocked(&edit.changes).or_else(|| oversized(&edit)) {
            self.revert(project);
            return Err(why);
        }
        self.shown.clone_from(project);
        self.revision = project.revision();
        self.past.record(&edit);
        self.submit(edit);
        Ok(true)
    }

    fn submit(&mut self, edit: Edit) {
        if let Some(edit) = self.ticket.replica.record(edit) {
            self.client.send(&Request::Submit(edit));
        }
    }

    /// Undo or redo an own edit. None when there is nothing left.
    pub fn step(
        &mut self,
        project: &mut ProjectSnapshot,
        redo: bool,
    ) -> Result<Option<Undone>, Blocked> {
        self.push(project)?;
        // Look first, so a step that is not possible right now stays available.
        let next = self.past.next(redo).unwrap_or_default();
        if let Some(why) = self.blocked(next) {
            return Err(why);
        }
        let Some(stepped) = self.past.step(project, redo) else {
            return Ok(None);
        };
        self.revision = project.revision();
        let mut undone = Undone {
            changes: vec![],
            kept: stepped.kept,
        };
        if let Some(edit) = stepped.edit {
            self.shown.clone_from(project);
            undone.changes.clone_from(&edit.changes);
            self.submit(edit);
        }
        Ok(Some(undone))
    }

    /// Repeat a refused edit and replace what others did in the meantime. Only call this
    /// when the person asked for it.
    pub fn insist(&mut self, project: &mut ProjectSnapshot, edit: &Edit) -> Result<bool, Blocked> {
        self.push(project)?;
        let changes = resolve(project, &edit.changes, Policy::Force)
            .map(|resolved| resolved.changes)
            .unwrap_or_default();
        if changes.is_empty() || write(project, &changes).is_err() {
            return Ok(false);
        }
        self.push(project)
    }

    /// Next news, already applied to the project. Call [`Self::push`] before, and repeat
    /// this until it returns None.
    pub fn pull(&mut self, project: &mut ProjectSnapshot) -> Option<News> {
        loop {
            if let Some(news) = self.news.pop_front() {
                return Some(news);
            }
            let Some(signal) = self.client.poll() else {
                break;
            };
            if let Some(news) = self.handle(signal, project) {
                return Some(news);
            }
        }
        if self.stale {
            self.rebuild(project);
            return Some(News::Rebuilt);
        }
        None
    }

    fn handle(&mut self, signal: Signal, project: &mut ProjectSnapshot) -> Option<News> {
        match signal {
            Signal::Open { .. } => {
                self.deaf = false;
                self.client.send(&Request::Hello(Hello {
                    name: self.ticket.name.clone(),
                    key: self.ticket.keys.first().cloned(),
                    resume: self.ticket.replica.resume(),
                }));
                None
            }
            Signal::Message(_) if self.deaf => None,
            // The visit is over, whatever the last connection still reports.
            Signal::Lost(_) | Signal::Ended(_) if self.phase == Phase::Mismatch => None,
            Signal::Lost(error) => {
                self.lost();
                self.turn(Phase::Away(error))
            }
            Signal::Ended(end) => {
                self.lost();
                self.turn(Phase::Ended(end))
            }
            Signal::File(digest) => Some(News::Ready(digest)),
            Signal::FileFailed(digest, error) => Some(News::NotReady(digest, error)),
            Signal::Message(event) => self.message(event, project),
        }
    }

    fn turn(&mut self, phase: Phase) -> Option<News> {
        if self.phase == phase {
            return None;
        }
        self.phase = phase;
        Some(News::Phase(phase))
    }

    /// Nothing short-lived outlasts the connection.
    fn lost(&mut self) {
        self.ticket.replica.lost();
        self.seen.clear();
        self.held.clear();
        self.previews.clear();
        self.holding.clear();
        self.denied.clear();
        self.previewing = false;
        let me = self.me();
        for person in &mut self.people {
            person.online = person.online && person.id == me;
        }
    }

    fn message(&mut self, event: Event, project: &mut ProjectSnapshot) -> Option<News> {
        match &event {
            Event::Commit(commit) if commit.author == self.me() => {
                self.past.accepted(commit.edit.id);
            }
            Event::Snapshot { settled, .. } => {
                settled.iter().for_each(|edit| self.past.accepted(*edit));
            }
            _ => {}
        }
        match self.ticket.replica.take(&event) {
            Step::Nothing => {}
            Step::Changed { by, changes } => {
                let simple = by != self.me() && self.waiting() == 0 && !self.stale;
                if simple && write(&mut self.shown, &changes).is_ok() {
                    // The open scene of the editor can be another one, but the content of
                    // both is the same, so a failure here is not possible.
                    self.stale = write(project, &changes).is_err();
                    self.revision = project.revision();
                } else {
                    self.stale = true;
                }
                return Some(News::Changed { by, changes });
            }
            Step::Rebuilt => self.stale = true,
            Step::Live(waiting) => {
                self.mismatches = 0;
                if self.role() < Role::Editor {
                    self.give_up();
                } else {
                    for edit in waiting {
                        self.client.send(&Request::Submit(edit));
                    }
                }
                return self.turn(Phase::Live);
            }
            Step::Refused { edit, why } => {
                self.past.refused(edit.id);
                self.stale = true;
                return Some(News::Refused { edit, why });
            }
            Step::Broken => {
                self.mismatches += 1;
                self.deaf = true;
                self.lost();
                if self.mismatches >= MISMATCHES {
                    self.client.stop();
                    return self.turn(Phase::Mismatch);
                }
                self.client.again();
                return self.turn(Phase::Connecting);
            }
        }
        match event {
            Event::Welcome(welcome) => {
                self.meet(welcome.people);
                self.files = welcome.files;
                self.flames = welcome.flames;
                self.open_previews = welcome.open_previews;
                self.ticket.title = welcome.name;
                self.seen.clear();
                self.held.clear();
                self.previews.clear();
                Some(News::Entered)
            }
            Event::People(people) => {
                self.meet(people);
                Some(News::People)
            }
            Event::Presence { who, seen } => {
                match seen {
                    Some(presence) if presence.valid() => {
                        let at = Instant::now();
                        self.seen.insert(who, Seen { presence, at });
                    }
                    _ => {
                        self.seen.remove(&who);
                    }
                }
                None
            }
            Event::Held { who, objects } => {
                if objects.is_empty() {
                    self.held.remove(&who);
                } else if who != self.me() {
                    self.held.insert(who, objects.into_iter().collect());
                }
                Some(News::Held)
            }
            Event::HoldRefused { by } => {
                self.denied = std::mem::take(&mut self.holding);
                Some(News::HoldRefused { by })
            }
            Event::Preview { who, changes } => {
                match changes.filter(|changes| fits(changes)) {
                    Some(changes) => self.previews.insert(who, changes),
                    None => self.previews.remove(&who),
                };
                Some(News::Preview { who })
            }
            Event::OpenPreviews(open) => {
                self.open_previews = open;
                Some(News::People)
            }
            Event::File(info) => {
                if !self.files.contains(&info) {
                    self.files.push(info);
                }
                Some(News::File(info))
            }
            Event::Files(files) => {
                self.files = files;
                Some(News::Files)
            }
            Event::Stored(info) => {
                self.client.delivered(&info);
                Some(News::Delivered(info))
            }
            Event::NoSpace(info) => {
                self.client.delivered(&info);
                Some(News::NoSpace(info))
            }
            Event::Invitations(list) => {
                self.invitations = list;
                Some(News::People)
            }
            _ => None,
        }
    }

    fn meet(&mut self, people: Vec<Person>) {
        let before = self.role();
        self.people = people;
        if let Some(me) = self.person(self.me()) {
            self.ticket.role = me.role;
        }
        if self.role() < Role::Editor {
            // After an interruption, the room can have accepted some edits before it changed
            // the role. The messages up to the next `Live` tell which ones.
            if self.ticket.replica.live() {
                self.give_up();
            }
        } else if before < Role::Editor {
            // The room ignores files of a viewer.
            self.client.repeat_offers();
        }
    }

    /// Someone who became a viewer gets the edits without an answer back, because the room
    /// would refuse them one by one.
    fn give_up(&mut self) {
        for edit in self.ticket.replica.abandon() {
            self.past.refused(edit.id);
            let why = Refusal::ReadOnly;
            self.news.push_back(News::Refused { edit, why });
            self.stale = true;
        }
    }

    /// Hold objects during a drag. Call it in every frame with the present list, also with
    /// an empty one.
    pub fn hold(&mut self, objects: BTreeSet<EntityUid>, now: Instant) {
        let recent = now.duration_since(self.renewed) < RENEW;
        let same = objects == self.holding && (objects.is_empty() || recent);
        // The others wait for the end of a drag, so letting go is never put off.
        let refused = !objects.is_empty() && objects == self.denied && recent;
        if self.phase != Phase::Live || same || refused {
            return;
        }
        self.renewed = now;
        self.denied.clear();
        let list = objects.iter().copied().take(MAX_HELD).collect();
        self.client.send(&Request::Hold(list));
        self.holding = objects;
    }

    /// Show the others what this person looks at and does. The room accepts about 120
    /// messages per second from one person, so 20 pictures per second are plenty.
    pub fn present(&self, presence: &Presence) {
        if self.phase != Phase::Live {
            return;
        }
        let mut presence = presence.clone();
        // A strange name of an object must not hide everything else.
        presence.subject = presence.subject.and_then(|name| subject(&name));
        if presence.valid() {
            self.client.present(presence);
        }
    }

    /// Show a proposal that waits for approval, or clear it. The others see nothing while it
    /// is too large or cannot be drawn.
    pub fn preview(&mut self, changes: Option<Vec<Change>>) {
        if self.phase != Phase::Live {
            return;
        }
        let shown = changes
            .filter(|changes| fits(changes))
            .and_then(|changes| encode(&Request::Preview(Some(changes))))
            .filter(|data| data.len() <= MAX_PREVIEW_BYTES);
        let before = std::mem::replace(&mut self.previewing, shown.is_some());
        match shown {
            Some(data) => self.client.push(data),
            None if before => self.client.send(&Request::Preview(None)),
            None => {}
        }
    }

    /// Send a request of the owner.
    pub fn manage(&self, request: &Request) {
        if self.phase == Phase::Live {
            self.client.send(request);
        }
    }

    /// Offer a file of this computer to the room.
    pub fn provide(&self, info: FileInfo, data: Arc<Vec<u8>>) {
        self.client.provide(info, data);
    }

    /// Download a file of the room.
    pub fn fetch(&self, info: FileInfo) {
        self.client.fetch(info);
    }

    /// Try to connect now instead of at the end of the pause.
    pub fn hurry(&self) {
        self.client.hurry();
    }

    /// Leave the room. The returned ticket allows to come back.
    pub fn leave(self) -> Ticket {
        self.client.finish();
        self.ticket
    }
}

/// A proposal is drawn without being a part of the project, so it is checked on both sides.
fn fits(proposal: &[Change]) -> bool {
    proposal.len() <= MAX_PREVIEW && drawable(proposal)
}

fn oversized(edit: &Edit) -> Option<Blocked> {
    // Only a very large paste can come near the limit.
    if edit.changes.len() < 4_000 {
        return None;
    }
    let size = encode(&Request::Submit(edit.clone())).map_or(usize::MAX, |data| data.len());
    (size > MAX_EDIT).then_some(Blocked::TooLarge)
}
