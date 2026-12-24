//! Rules of a room without any network code. Every message goes through here, and nothing
//! a visitor says about themselves counts: their role and name come from the room.

mod files;
#[cfg(test)]
mod tests;

use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant, SystemTime},
};

use rengine_collab::{
    change::{self, Change, Clash, Edit, Refusal, Target},
    depot::Depot,
    message::{
        Checksum, Commit, Denial, Event, Hello, Invitation, Key, MAX_CONFLICTS, MAX_EDIT, MAX_HELD,
        MAX_INVITES, MAX_MESSAGE, MAX_ONLINE, MAX_PEOPLE, MAX_PREVIEW, MAX_PREVIEW_BYTES,
        MAX_VIEWER_MESSAGE, Person, Presence, Request, Role, Welcome, label,
    },
    outbox::{Encoded, Outbox},
    wire::{Identity, encode},
};
use rengine_core::EntityUid;
use tokio::sync::Notify;
use uuid::Uuid;

use crate::{
    limits::{self, Size},
    store::{self, Done, FILES, Log, MAX_NAME, Member, People, Record, RoomError, Work},
};
use files::{GRACE, Upload, intact};

/// A hold ends when its owner stops repeating it.
const LEASE: Duration = Duration::from_secs(3);
/// Unsent bytes that count as a connection which cannot keep up.
const BACKLOG: usize = 3 * MAX_MESSAGE;
/// Pause between two checkpoints while edits arrive.
const CHECKPOINT: Duration = Duration::from_secs(10);
/// Colors that the editor can tell apart.
const COLORS: u8 = 12;
/// People who can be here at once without the owner, who always finds the last place.
const GUESTS: usize = MAX_ONLINE - 1;
/// What a message adds to the edit inside it.
const ENVELOPE: usize = r#"{"submit":}"#.len();

/// Way back to one connection.
pub(crate) struct Link {
    pub outbox: Outbox,
    /// Largest message this connection may send.
    pub limit: Arc<AtomicUsize>,
    /// Ends the connection without waiting for the rest.
    pub cut: Notify,
    /// The room said its last word. The connection ends soon, whatever the visitor does.
    pub over: Notify,
}

impl Default for Link {
    fn default() -> Self {
        Self {
            outbox: Outbox::default(),
            limit: Arc::new(MAX_VIEWER_MESSAGE.into()),
            cut: Notify::new(),
            over: Notify::new(),
        }
    }
}

impl Link {
    fn push(&self, message: Encoded) {
        if self.outbox.push(message) > BACKLOG {
            self.cut.notify_one();
        }
    }
    fn send(&self, event: &Event) {
        if let Some(data) = encode(event) {
            self.push(Arc::new(data));
        }
    }
    /// Send what is waiting, then end.
    fn end(&self) {
        self.outbox.close();
        self.over.notify_one();
    }
    /// Say why, then end.
    pub fn deny(&self, why: Denial) {
        self.send(&Event::Denied(why));
        self.end();
    }
}

/// Connection of a person. A newer connection of the same person makes it invalid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Visitor {
    pub person: Uuid,
    turn: u64,
}

struct Guest {
    turn: u64,
    link: Arc<Link>,
    presence: Option<Presence>,
    held: BTreeSet<EntityUid>,
    held_until: Instant,
    preview: Option<Vec<Change>>,
}

/// Whether the file with the people is up to date.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kept {
    Yes,
    /// Something changed, and nobody may hear about it before it is on disk.
    No,
    /// The disk refused. The next tick tries again.
    Failed,
}

pub(crate) struct Room {
    folder: PathBuf,
    record: Record,
    people: People,
    log: Log,
    depot: Depot,
    guests: BTreeMap<Uuid, Guest>,
    uploads: BTreeMap<Checksum, Upload>,
    /// Arrival of new files that no edit may use yet.
    fresh: BTreeMap<EntityUid, Instant>,
    turn: u64,
    size: Size,
    kept: Kept,
    /// Time of the last checkpoint.
    checked: Instant,
    closed: bool,
}

/// Seconds since 1970.
pub(crate) fn clock() -> u64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |time| time.as_secs())
}

impl Room {
    pub fn open(folder: &Path) -> Result<Self, RoomError> {
        let (record, mut people, log) = store::open(folder)?;
        let depot = Depot::open(folder.join(FILES))?;
        depot.tidy();
        // Nobody should wait for a file that is no longer here.
        let count = people.files.len();
        people.files.retain(|info| intact(&depot, info));
        let kept = if people.files.len() == count {
            Kept::Yes
        } else {
            Kept::No
        };
        Ok(Self {
            folder: folder.into(),
            size: Size::of(&record.project),
            record,
            people,
            log,
            depot,
            guests: BTreeMap::new(),
            uploads: BTreeMap::new(),
            fresh: BTreeMap::new(),
            turn: 0,
            kept,
            checked: Instant::now(),
            closed: false,
        })
    }

    pub fn id(&self) -> Uuid {
        self.record.id
    }
    pub fn identity(&self) -> &Identity {
        &self.record.identity
    }

    /// Save the people after a change. Nothing leaves this computer before the running call
    /// ends, so nobody hears about a decision that a restart would forget.
    fn keep_people(&mut self, again: bool) {
        if self.kept == Kept::No || again && self.kept == Kept::Failed {
            let saved = store::save_people(&self.folder, &self.people);
            self.kept = if saved.is_ok() {
                Kept::Yes
            } else {
                Kept::Failed
            };
        }
    }

    /// Secret behind a public key name. Outdated keys stay known, so their owner hears the
    /// real reason instead of a general refusal.
    pub fn secret(&self, id: &[u8; 16]) -> Option<[u8; 32]> {
        let members = self.people.members.iter().map(|m| &m.key);
        let invites = self.people.invites.iter().map(|i| &i.key);
        members
            .chain(invites)
            .find(|key| key.id == *id)
            .map(|key| key.secret)
    }

    fn member(&self, person: Uuid) -> Option<&Member> {
        let mut members = self.people.members.iter();
        members.find(|m| m.person.id == person && !m.removed)
    }
    fn member_mut(&mut self, person: Uuid) -> Option<&mut Member> {
        let mut members = self.people.members.iter_mut();
        members.find(|m| m.person.id == person && !m.removed)
    }
    fn role(&self, person: Uuid) -> Role {
        self.member(person).map_or(Role::Viewer, |m| m.person.role)
    }

    fn everyone(&self) -> Vec<Person> {
        let members = self.people.members.iter().filter(|m| !m.removed);
        members.map(|m| m.person.clone()).collect()
    }

    /// Send to everyone who may see it.
    fn publish(&self, event: &Event, except: Option<Uuid>, allowed: impl Fn(Uuid) -> bool) {
        let mut data = None;
        for (person, guest) in &self.guests {
            if Some(*person) == except || !allowed(*person) {
                continue;
            }
            if data.is_none() {
                data = encode(event).map(Arc::new);
            }
            let Some(data) = &data else { return };
            guest.link.push(data.clone());
        }
    }
    fn announce_people(&self) {
        self.publish(&Event::People(self.everyone()), None, |_| true);
    }
    fn announce_invites(&self) {
        let event = Event::Invitations(self.people.invites.clone());
        self.publish(&event, None, |p| self.role(p) == Role::Owner);
    }
    fn sees_previews(&self, person: Uuid) -> bool {
        self.people.open_previews || self.role(person) >= Role::Editor
    }

    /// A free name that nobody can mistake for someone else.
    fn free_name(&self, wanted: &str, person: Option<Uuid>) -> String {
        let base = label(wanted, MAX_NAME).unwrap_or_else(|| "?".into());
        let taken = |name: &str| {
            self.people.members.iter().any(|m| {
                !m.removed
                    && Some(m.person.id) != person
                    && m.person.name.to_lowercase() == name.to_lowercase()
            })
        };
        let mut name = base.clone();
        for n in 2.. {
            if !taken(&name) {
                break;
            }
            let base: String = base.chars().take(MAX_NAME - 3).collect();
            name = format!("{} {n}", base.trim_end());
        }
        name
    }

    fn free_color(&self) -> u8 {
        let used = |color: &u8| {
            let mut people = self.people.members.iter().filter(|m| !m.removed);
            people.any(|m| m.person.color == *color)
        };
        let next = self.people.members.len() % usize::from(COLORS);
        (0..COLORS).find(|c| !used(c)).unwrap_or(next as u8)
    }

    /// Whether someone has to wait for a place.
    fn full(&self, person: Option<Uuid>) -> bool {
        let guest = |person: Uuid| self.role(person) != Role::Owner;
        let others = self.guests.keys().filter(|p| Some(**p) != person);
        person.is_none_or(guest) && others.filter(|p| guest(**p)).count() >= GUESTS
    }

    /// Find or create the person behind a key.
    fn admit(&mut self, key: &[u8; 16], hello: &Hello, now: u64) -> Result<Uuid, Denial> {
        let known = |key: &[u8; 16]| self.people.members.iter().find(|m| m.key.id == *key);
        // The answer to a first visit can get lost. The second attempt is no second person.
        let own = hello.key.as_ref();
        let again = own.and_then(|own| known(&own.id).filter(|m| m.key == *own));
        if let Some(member) = known(key).or(again) {
            if member.removed {
                return Err(Denial::Removed);
            }
            let id = member.person.id;
            if self.full(Some(id)) {
                return Err(Denial::Full);
            }
            let name = self.free_name(&hello.name, Some(id));
            if let Some(member) = self.member_mut(id)
                && member.person.name != name
            {
                member.person.name = name;
                self.kept = Kept::No;
            }
            return Ok(id);
        }
        let place = self.people.invites.iter().position(|i| i.key.id == *key);
        let place = place.ok_or(Denial::Revoked)?;
        let invite = &self.people.invites[place];
        if invite.revoked {
            return Err(Denial::Revoked);
        }
        if invite.expires <= now {
            return Err(Denial::Expired);
        }
        if invite.uses == 0 {
            return Err(Denial::Used);
        }
        let own = own.filter(|own| self.secret(&own.id).is_none());
        let own = own.ok_or(Denial::Rejected)?.clone();
        if self.full(None) {
            return Err(Denial::Full);
        }
        let person = Person {
            id: Uuid::new_v4(),
            name: self.free_name(&hello.name, None),
            color: self.free_color(),
            role: invite.role,
            online: false,
        };
        if self.people.members.len() >= MAX_PEOPLE {
            // People who were removed only stay to hear about it.
            let old = self.people.members.iter().position(|m| m.removed);
            self.people.members.remove(old.ok_or(Denial::Full)?);
        }
        let id = person.id;
        self.people.members.push(Member {
            person,
            key: own,
            invite: Some(*key),
            removed: false,
        });
        self.people.invites[place].uses -= 1;
        self.kept = Kept::No;
        self.announce_invites();
        Ok(id)
    }

    /// Receive someone who proved to know a key.
    pub fn enter(
        &mut self,
        key: &[u8; 16],
        hello: &Hello,
        link: Arc<Link>,
        now: Instant,
        clock: u64,
    ) -> Result<Visitor, Denial> {
        if self.closed {
            return Err(Denial::Closed);
        }
        let person = self.admit(key, hello, clock)?;
        if let Some(old) = self.guests.remove(&person) {
            old.link.deny(Denial::Replaced);
            self.forget(person, &old);
        }
        self.turn += 1;
        if let Some(member) = self.member_mut(person) {
            member.person.online = true;
        }
        let role = self.role(person);
        link.limit.store(limit(role), Ordering::Relaxed);
        self.announce_people();
        link.send(&Event::Welcome(Box::new(Welcome {
            you: person,
            name: self.record.name.clone(),
            epoch: self.record.epoch,
            people: self.everyone(),
            files: self.people.files.clone(),
            flames: self.record.flames.clone(),
            open_previews: self.people.open_previews,
        })));
        self.catch_up(hello, &link);
        for (who, guest) in &self.guests {
            let who = *who;
            if let Some(seen) = &guest.presence {
                let seen = Some(self.visible(seen, person));
                link.send(&Event::Presence { who, seen });
            }
            if !guest.held.is_empty() {
                let objects = guest.held.iter().copied().collect();
                link.send(&Event::Held { who, objects });
            }
            if guest.preview.is_some() && self.sees_previews(person) {
                let changes = guest.preview.clone();
                link.send(&Event::Preview { who, changes });
            }
        }
        if role == Role::Owner {
            link.send(&Event::Invitations(self.people.invites.clone()));
        }
        let guest = Guest {
            turn: self.turn,
            link,
            presence: None,
            held: BTreeSet::new(),
            held_until: now,
            preview: None,
        };
        self.guests.insert(person, guest);
        self.keep_people(false);
        Ok(Visitor {
            person,
            turn: self.turn,
        })
    }

    /// Missing edits, or the whole project when there are too many of them.
    fn catch_up(&self, hello: &Hello, link: &Link) {
        let resume = hello.resume.as_ref();
        let tail = resume
            .filter(|r| r.epoch == self.record.epoch)
            .and_then(|r| self.log.since(r.seq, self.record.seq));
        match tail {
            Some(tail) => {
                for commit in tail {
                    link.send(&Event::Commit(commit.clone()));
                }
            }
            None => {
                let waiting = resume.map_or(&[][..], |r| &r.waiting);
                let settled = waiting.iter().copied();
                link.send(&Event::Snapshot {
                    seq: self.record.seq,
                    project: Box::new(self.record.project.clone()),
                    settled: settled
                        .filter(|id| self.record.settled.contains(id))
                        .collect(),
                });
            }
        }
        link.send(&Event::Live {
            seq: self.record.seq,
            digest: change::digest(&self.record.project),
        });
    }

    fn current(&self, visitor: Visitor) -> bool {
        let guest = self.guests.get(&visitor.person);
        guest.is_some_and(|g| g.turn == visitor.turn)
    }

    /// The connection of a visitor ended.
    pub fn leave(&mut self, visitor: Visitor) {
        if !self.current(visitor) {
            return;
        }
        if let Some(guest) = self.guests.remove(&visitor.person) {
            guest.link.end();
            if let Some(member) = self.member_mut(visitor.person) {
                member.person.online = false;
            }
            self.forget(visitor.person, &guest);
            self.announce_people();
        }
        self.keep_people(false);
    }

    /// Clear everything short-lived of someone at the others.
    fn forget(&mut self, who: Uuid, old: &Guest) {
        // Their unfinished files continue when they come back.
        self.drop_uploads(who);
        for guest in self.guests.values() {
            guest.link.outbox.forget(who);
        }
        self.publish(&Event::Presence { who, seen: None }, None, |_| true);
        if !old.held.is_empty() {
            let objects = vec![];
            self.publish(&Event::Held { who, objects }, None, |_| true);
        }
        if old.preview.is_some() {
            let changes = None;
            self.publish(&Event::Preview { who, changes }, None, |_| true);
        }
    }

    /// Handle one message. An error ends the connection.
    pub fn message(
        &mut self,
        visitor: Visitor,
        request: Request,
        now: Instant,
    ) -> Result<(), Denial> {
        if !self.current(visitor) {
            // They heard the real reason already.
            return Err(Denial::Replaced);
        }
        let result = self.handle(visitor, request, now);
        self.keep_people(false);
        result
    }

    fn handle(&mut self, visitor: Visitor, request: Request, now: Instant) -> Result<(), Denial> {
        let who = visitor.person;
        let role = self.role(who);
        let edits = role >= Role::Editor;
        match request {
            Request::Hello(_) => return Err(Denial::Rejected),
            Request::Ping(sent) => self.reply(who, &Event::Pong(sent)),
            Request::Leave => self.leave(visitor),
            Request::Presence(presence) => self.presence(who, presence)?,
            Request::Submit(edit) => self.submit(who, edit),
            Request::Fetch { digest, offset } => self.fetch(who, digest, offset),
            // A role can change while a message is on its way, so these are no offence.
            Request::Hold(objects) if edits => self.hold(who, objects, now)?,
            Request::Preview(changes) if edits => {
                let fair = |changes: &Vec<Change>| {
                    changes.len() <= MAX_PREVIEW
                        && limits::length(changes) <= MAX_PREVIEW_BYTES
                        && change::drawable(changes)
                };
                if !changes.iter().all(fair) {
                    return Err(Denial::Rejected);
                }
                self.preview(who, changes);
            }
            Request::Offer(info) if edits => self.offer(who, info),
            Request::Hold(_) | Request::Preview(_) | Request::Offer(_) => {}
            // Only the owner has the controls for the rest.
            _ if role != Role::Owner => return Err(Denial::Rejected),
            Request::Invite { role, hours, uses } => self.invite(role, hours, uses),
            Request::Revoke(id) => {
                for invite in &mut self.people.invites {
                    invite.revoked |= invite.key.id == id;
                }
                self.kept = Kept::No;
                self.announce_invites();
            }
            Request::Role { person, role } => self.assign(person, role),
            Request::Remove(person) => self.remove(person),
            Request::OpenPreviews(open) => self.open_previews(open),
        }
        Ok(())
    }

    fn reply(&self, to: Uuid, event: &Event) {
        if let Some(guest) = self.guests.get(&to) {
            guest.link.send(event);
        }
    }

    /// Picture of someone as another person may see it.
    fn visible(&self, presence: &Presence, viewer: Uuid) -> Presence {
        let mut seen = presence.clone();
        if !self.sees_previews(viewer) {
            seen.subject = None;
        }
        seen
    }

    fn presence(&mut self, who: Uuid, mut presence: Presence) -> Result<(), Denial> {
        if !presence.valid() {
            return Err(Denial::Rejected);
        }
        if self.role(who) < Role::Editor {
            // Everyone draws these objects at the given places. Someone who may only look
            // around moves nothing, not even for the eyes of the others.
            presence.moving.clear();
        }
        let mut full = None;
        let mut plain = None;
        for (person, guest) in &self.guests {
            if *person == who {
                continue;
            }
            let data = if presence.subject.is_none() || self.sees_previews(*person) {
                &mut full
            } else {
                &mut plain
            };
            if data.is_none() {
                let seen = Some(self.visible(&presence, *person));
                *data = encode(&Event::Presence { who, seen }).map(Arc::new);
            }
            if let Some(data) = data {
                guest.link.outbox.replace(who, data.clone());
            }
        }
        if let Some(guest) = self.guests.get_mut(&who) {
            guest.presence = Some(presence);
        }
        Ok(())
    }

    fn hold(&mut self, who: Uuid, objects: Vec<EntityUid>, now: Instant) -> Result<(), Denial> {
        if objects.len() > MAX_HELD {
            return Err(Denial::Rejected);
        }
        let objects: BTreeSet<_> = objects.into_iter().collect();
        let mut others = self.guests.iter().filter(|(person, _)| **person != who);
        let taken = others.find(|(_, g)| g.held_until > now && !g.held.is_disjoint(&objects));
        if let Some((&by, _)) = taken {
            self.reply(who, &Event::HoldRefused { by });
            return Ok(());
        }
        let Some(guest) = self.guests.get_mut(&who) else {
            return Ok(());
        };
        guest.held_until = now + LEASE;
        if guest.held != objects {
            guest.held = objects;
            let objects = guest.held.iter().copied().collect();
            self.publish(&Event::Held { who, objects }, Some(who), |_| true);
        }
        Ok(())
    }

    fn preview(&mut self, who: Uuid, changes: Option<Vec<Change>>) {
        let Some(guest) = self.guests.get_mut(&who) else {
            return;
        };
        if guest.preview.is_none() && changes.is_none() {
            return;
        }
        guest.preview = changes.clone();
        let event = Event::Preview { who, changes };
        self.publish(&event, Some(who), |p| self.sees_previews(p));
    }

    fn submit(&mut self, who: Uuid, edit: Edit) {
        if self.record.settled.contains(&edit.id) {
            return;
        }
        let id = edit.id;
        if let Err(why) = self.accept(who, edit) {
            self.reply(who, &Event::Refused { id, why });
        }
    }

    fn accept(&mut self, who: Uuid, edit: Edit) -> Result<(), Refusal> {
        if self.role(who) < Role::Editor {
            return Err(Refusal::ReadOnly);
        }
        if edit.changes.is_empty() {
            return Err(Refusal::Invalid);
        }
        // Everybody has to receive it with a few more words around it.
        if limits::length(&edit) + ENVELOPE > MAX_EDIT {
            return Err(Refusal::Limit);
        }
        let held = self.guests.iter().filter(|(person, _)| **person != who);
        for (by, guest) in held.filter(|(_, g)| !g.held.is_empty()) {
            for change in &edit.changes {
                if let Change::Object { id, .. } = change
                    && guest.held.contains(id)
                {
                    return Err(Refusal::Held {
                        object: *id,
                        by: *by,
                    });
                }
            }
        }
        let project = &self.record.project;
        let resolved = change::resolve(project, &edit.changes, change::Policy::Strict);
        let changes = resolved.map_err(|why| self.blame(why))?.changes;
        let models = limits::models(project, &changes, &self.record.retired);
        models.map_err(|why| self.blame(why))?;
        let size = self.size.after(project, &changes)?;
        let commit = Commit {
            seq: self.record.seq + 1,
            author: who,
            edit,
        };
        let mut line = encode(&commit).ok_or(Refusal::Invalid)?;
        line.push(b'\n');
        // Nobody may see an edit that a restart would forget.
        self.log.append(&line).map_err(|_| Refusal::Storage)?;
        if change::write(&mut self.record.project, &changes).is_err() {
            self.log.cut(line.len());
            return Err(Refusal::Invalid);
        }
        self.record.settle(&commit);
        self.size = size;
        let targets: BTreeSet<_> = commit.edit.changes.iter().map(Change::target).collect();
        let event = Event::Commit(commit);
        self.publish(&event, None, |_| true);
        if let Event::Commit(commit) = event {
            self.log.keep(commit, line.len());
        }
        // The author applied the proposal, or changed the same things by hand.
        let proposal = self.guests.get(&who).and_then(|g| g.preview.as_ref());
        if proposal.is_some_and(|p| p.iter().any(|c| targets.contains(&c.target()))) {
            self.preview(who, None);
        }
        Ok(())
    }

    /// Name the person behind each conflict. One look through the history answers it for all
    /// of them, because a large edit can have thousands.
    fn blame(&self, why: Refusal) -> Refusal {
        let Refusal::Conflict(mut conflicts) = why else {
            return why;
        };
        conflicts.truncate(MAX_CONFLICTS);
        let mut open: BTreeMap<Target, Vec<usize>> = BTreeMap::new();
        for (n, conflict) in conflicts.iter().enumerate() {
            // Someone who changed the item did not necessarily lock or use it.
            if !matches!(conflict.clash, Clash::InUse | Clash::Locked) {
                open.entry(conflict.target.clone()).or_default().push(n);
            }
        }
        for commit in self.log.newest() {
            if open.is_empty() {
                break;
            }
            for change in &commit.edit.changes {
                let mut found = |list: &mut Vec<usize>, all: bool| {
                    list.retain(|n| {
                        let conflict = &mut conflicts[*n];
                        let guilty = match &conflict.clash {
                            Clash::Fields(fields) => all || change.touches(fields),
                            _ => true,
                        };
                        if guilty {
                            conflict.by = Some(commit.author);
                        }
                        !guilty
                    });
                    !list.is_empty()
                };
                if let Change::Scene {
                    name,
                    exists: false,
                } = change
                {
                    // Everything in it went with the scene.
                    open.retain(|target, list| match target {
                        Target::Object(scene, _) | Target::Light(scene) if scene == name => {
                            found(list, true)
                        }
                        _ => true,
                    });
                }
                let target = change.target();
                if let Some(list) = open.get_mut(&target)
                    && !found(list, false)
                {
                    open.remove(&target);
                }
            }
        }
        Refusal::Conflict(conflicts)
    }

    fn invite(&mut self, role: Role, hours: u32, uses: u8) {
        let Some(key) = Key::generate().filter(|_| role != Role::Owner) else {
            return;
        };
        let now = clock();
        let dead = |i: &Invitation| i.revoked || i.uses == 0 || i.expires <= now;
        while self.people.invites.len() >= MAX_INVITES {
            let old = self.people.invites.iter().position(dead).unwrap_or(0);
            self.people.invites.remove(old);
        }
        self.people.invites.push(Invitation {
            key,
            role,
            expires: now + u64::from(hours.clamp(1, 24 * 30)) * 3600,
            uses: uses.clamp(1, MAX_ONLINE as u8),
            revoked: false,
        });
        self.kept = Kept::No;
        self.announce_invites();
    }

    fn assign(&mut self, person: Uuid, role: Role) {
        let Some(member) = self.member_mut(person) else {
            return;
        };
        // A room has exactly one owner.
        if role == Role::Owner || member.person.role == Role::Owner || member.person.role == role {
            return;
        }
        member.person.role = role;
        self.kept = Kept::No;
        if let Some(guest) = self.guests.get(&person) {
            // Edits on their way were made with the old role, so the limit never shrinks.
            guest.link.limit.fetch_max(limit(role), Ordering::Relaxed);
        }
        if role == Role::Viewer {
            self.release(person);
            self.preview(person, None);
            self.drop_uploads(person);
            let last = self.guests.get_mut(&person).and_then(|g| g.presence.take());
            if let Some(last) = last {
                // It can end in the middle of a drag.
                let _ = self.presence(person, last);
            }
        }
        self.announce_people();
        self.refresh_previews(person);
    }

    fn release(&mut self, who: Uuid) {
        if let Some(guest) = self.guests.get_mut(&who)
            && !std::mem::take(&mut guest.held).is_empty()
        {
            let objects = vec![];
            self.publish(&Event::Held { who, objects }, Some(who), |_| true);
        }
    }

    /// Show or hide all proposals after a permission changed.
    fn refresh_previews(&self, person: Uuid) {
        let Some(viewer) = self.guests.get(&person) else {
            return;
        };
        let allowed = self.sees_previews(person);
        for (&who, guest) in self.guests.iter().filter(|(who, _)| **who != person) {
            if guest.preview.is_some() {
                let changes = guest.preview.clone().filter(|_| allowed);
                viewer.link.send(&Event::Preview { who, changes });
            }
            if let Some(presence) = &guest.presence {
                let seen = Some(self.visible(presence, person));
                // An older picture that did not leave yet may say too much.
                if let Some(data) = encode(&Event::Presence { who, seen }) {
                    viewer.link.outbox.replace(who, Arc::new(data));
                }
            }
        }
    }

    fn remove(&mut self, person: Uuid) {
        let Some(member) = self.member_mut(person) else {
            return;
        };
        if member.person.role == Role::Owner {
            return;
        }
        member.removed = true;
        member.person.online = false;
        // The link they used would let them in again as somebody new.
        let invite = member.invite;
        for old in &mut self.people.invites {
            old.revoked |= Some(old.key.id) == invite;
        }
        self.kept = Kept::No;
        if let Some(guest) = self.guests.remove(&person) {
            guest.link.deny(Denial::Removed);
            self.forget(person, &guest);
        }
        self.announce_people();
        self.announce_invites();
    }

    fn open_previews(&mut self, open: bool) {
        if self.people.open_previews == open {
            return;
        }
        self.people.open_previews = open;
        self.kept = Kept::No;
        self.publish(&Event::OpenPreviews(open), None, |_| true);
        for person in self.guests.keys().copied().collect::<Vec<_>>() {
            if self.role(person) == Role::Viewer {
                self.refresh_previews(person);
            }
        }
    }

    /// Regular work. Returns what the disk has to do in the background.
    pub fn tick(&mut self, now: Instant) -> Option<Work> {
        let late = self.guests.iter().filter(|(_, g)| g.held_until <= now);
        for person in late.map(|(p, _)| *p).collect::<Vec<_>>() {
            self.release(person);
        }
        self.keep_people(true);
        self.fresh.retain(|_, arrived| arrived.elapsed() < GRACE);
        let new = self.log.saved != self.record.seq;
        let due = new && now.duration_since(self.checked) >= CHECKPOINT;
        if due {
            self.checked = now;
        }
        self.log.work(due.then(|| self.record.clone()))
    }

    /// The disk finished the work of a tick, or could not.
    pub fn done(&mut self, done: &Done) {
        self.log.done(done, self.record.seq);
    }

    /// End all connections and save. The journal has every edit even if this fails.
    pub fn close(&mut self) -> io::Result<()> {
        self.closed = true;
        for guest in std::mem::take(&mut self.guests).into_values() {
            guest.link.deny(Denial::Closed);
        }
        self.uploads.clear();
        self.depot.pause();
        let people = if self.kept == Kept::Yes {
            Ok(())
        } else {
            store::save_people(&self.folder, &self.people)
        };
        store::save(&self.folder, &self.record).and(people)
    }
}

fn limit(role: Role) -> usize {
    if role >= Role::Editor {
        MAX_MESSAGE
    } else {
        MAX_VIEWER_MESSAGE
    }
}
