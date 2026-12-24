//! Opening, joining and leaving a room. The project of a guest is a normal local project
//! that belongs to a room, so it also opens without one.

use std::{collections::BTreeMap, fs};

use rengine_core::SceneCommand;
use rengine_game::project::Document;
use rengine_ui::room::Reach;

use super::{keeper::NO_START, *};
use crate::projects::atomic;

type Result<T> = std::result::Result<T, String>;

const NO_NAME: &str = "Enter the name that the others should see.";
const NO_HOST: &str = "This is not a valid address. Use a name or an IP address without spaces.";
const NO_FOLDER: &str = "Could not create a folder for the shared project.";
const UNKNOWN: &str = "This room is not in the list anymore. Ask the owner for a new invitation.";
const OWN: &str = "This is your own room. Open it from the list.";
const MISMATCH: &str =
    "This editor could not follow the room. Everyone needs the same version of REngine.";
const LARGE: &str = "Your changes from outside the room are too large for it. They stay in the project on this computer.";
const MOVED: &str = "The port of this room was in use, so it has a new one. Old links and returning friends need a new invitation.";

/// Entry of someone who visits a room of their own from a second window. Its key and its files
/// stay apart from those of the room.
fn visitor(room: Uuid) -> Uuid {
    Uuid::from_u128(!room.as_u128())
}

impl Room {
    /// Another window of this editor runs the room right now.
    fn elsewhere(&self, id: Uuid) -> bool {
        // This one may still be busy with closing it.
        self.closing != Some(id) && rengine_server::running(&self.shelf.place(id).room())
    }

    /// Entry for a link. People without a second computer try their room in a second window.
    fn entry(&self, room: Uuid) -> Uuid {
        if self.elsewhere(room) {
            visitor(room)
        } else {
            room
        }
    }

    /// Leave everything about a room behind, except the local copy of its project.
    fn forget(&mut self, id: Uuid) {
        self.left.take_if(|(left, _)| *left == id);
        self.shelf.forget(id);
    }

    /// The editor did not enter the room after all. Later work in the open project still
    /// counts from the state that the room knows.
    fn stay_outside(&mut self, id: Uuid, base: Option<ProjectSnapshot>) {
        if let Some(base) = base
            && self.shelf.row(id).is_some()
        {
            self.left = Some((id, base));
        }
    }
}

impl EditorSession {
    /// Carry out what the person chose in the room dialog.
    pub(crate) fn room_command(&mut self, command: Command) {
        self.room.notice = None;
        if let Err(why) = self.obey(command) {
            self.room.notice = Some(Notice::error(why));
        }
    }

    fn obey(&mut self, command: Command) -> Result<()> {
        let request = match command {
            Command::Dismiss => return Ok(()),
            Command::Open(name, reach) => return self.open_room(&name, reach),
            Command::Join { link, name } => return self.join_room(&link, &name),
            Command::Return(id) => return self.return_to_room(id, None),
            Command::Forget(id) => {
                let open = self.room.visit.as_ref().is_some_and(|v| v.id == id);
                if open || self.room.opening.as_ref().is_some_and(|o| o.id == id) {
                    self.part_room(None);
                } else if self.room.elsewhere(id) {
                    return Err(RoomError::InUse.to_string());
                }
                self.room.forget(id);
                return Ok(());
            }
            Command::Leave => {
                self.part_room(None);
                return Ok(());
            }
            Command::SharePreviews(share) => {
                self.room.shelf.index.share_previews = share;
                self.room.shelf.save();
                if let Some(visit) = self.room.entered_mut()
                    && let Some(proposal) = &mut visit.proposal
                {
                    // The next frame shows it again if that is wanted.
                    proposal.sent = false;
                    visit.seat.preview(None);
                }
                return Ok(());
            }
            Command::Retry => {
                if let Some(visit) = &self.room.visit {
                    visit.seat.hurry();
                }
                return Ok(());
            }
            Command::Visit(who) => {
                self.follow(None);
                self.go_to(who);
                return Ok(());
            }
            Command::Follow(who) => {
                self.follow(who);
                return Ok(());
            }
            Command::Peek(who) => {
                if let Some(visit) = self.room.entered_mut() {
                    visit.peek = who;
                }
                return Ok(());
            }
            Command::Settle(mine) => {
                self.settle(mine);
                return Ok(());
            }
            Command::Invite { role, hours, uses } => Request::Invite { role, hours, uses },
            Command::Revoke(key) => Request::Revoke(key),
            Command::Role(person, role) => Request::Role { person, role },
            Command::Remove(person) => Request::Remove(person),
            Command::OpenPreviews(open) => Request::OpenPreviews(open),
        };
        match self.room.entered() {
            Some(visit) if visit.seat.phase() == Phase::Live => visit.seat.manage(&request),
            _ => return Err("Wait until the room is connected.".into()),
        }
        Ok(())
    }

    /// Whether another project can take the place of the open one.
    fn free_to_move(&self) -> Result<()> {
        if self.room.visit.is_some() || self.room.opening.is_some() {
            return Err("Leave the open room first.".into());
        }
        if self.play.is_some() || self.studio.active() {
            return Err(BUSY.into());
        }
        if self.export.exporting() {
            return Err(RUNNING.into());
        }
        if !self.room.shelf.ready() {
            return Err(NO_FOLDER.into());
        }
        Ok(())
    }

    /// Unsaved work of another project is in the way. Ask, and continue after the answer.
    fn postpone(&mut self, wish: Wish) -> Option<Wish> {
        if self.files.view.screen == Screen::Editor && self.unsaved() {
            self.room.wish = Some(wish);
            self.files.view.screen = Screen::Confirm;
            return None;
        }
        Some(wish)
    }

    /// The question about unsaved work was answered.
    pub(super) fn grant_wish(&mut self) {
        match self.files.view.screen {
            Screen::Center => {
                let result = match self.room.wish.take() {
                    None => return,
                    Some(Wish::Join(ticket)) => {
                        self.join(*ticket);
                        Ok(())
                    }
                    Some(Wish::Return(id, invite)) => self.return_to_room(id, invite),
                };
                self.room.notice = result.err().map(Notice::error);
            }
            Screen::Editor => self.room.wish = None,
            _ => {}
        }
    }

    /// Take in what the worker finished.
    pub(super) fn poll_shelf(&mut self) {
        while let Some(done) = self.room.shelf.poll() {
            match done {
                Done::Opened(id, result) => self.start_visit(id, result),
                Done::Cancelled => {}
                Done::Finished(trouble) => {
                    // A full disk refuses many steps in a row, but one message is enough.
                    let known = std::mem::replace(&mut self.room.unsaved, trouble.is_some());
                    if let Some(why) = trouble.filter(|_| !known) {
                        self.explain(why);
                    }
                }
            }
        }
        if !self.room.shelf.busy() {
            self.room.closing = None;
            if self.room.opening.take().is_some() {
                self.room.notice = Some(Notice::error(NO_START));
            }
        }
    }

    /// Show a problem in the room dialog and below the scene.
    fn explain(&mut self, why: String) {
        self.message = Some(Notice::error(why.clone()));
        self.room.notice = Some(Notice::error(why));
    }

    /// Enter a room as soon as everything slow is done.
    fn begin(&mut self, opening: Opening, start: Start) {
        let job = Job::Open {
            id: opening.id,
            place: self.room.shelf.place(opening.id),
            start: Box::new(start),
            cancelled: opening.cancelled.clone(),
        };
        self.room.shelf.send(job);
        self.room.opening = Some(opening);
    }

    /// The connection begins.
    fn start_visit(&mut self, id: Uuid, result: Result<Box<Opened>>) {
        let opening = self.room.opening.take_if(|opening| opening.id == id);
        let (opening, opened) = match (opening, result) {
            (Some(opening), Ok(opened)) => (opening, *opened),
            (Some(opening), Err(why)) => {
                self.room.stay_outside(id, opening.base);
                self.room.notice = Some(Notice::error(why));
                return;
            }
            // The person gave up a moment ago.
            (None, Ok(opened)) => return self.room.quit(id, opened.seat, opened.host),
            (None, Err(_)) => return,
        };
        // This computer may be in another network by now.
        self.room.address = local_address();
        let place = self.room.shelf.place(id);
        self.room.visit = Some(Visit {
            id,
            seat: opened.seat,
            host: opened.host,
            listen: opened.listen,
            exchange: Exchange::new(place.files()),
            place,
            folder: opening.folder,
            base: opening.base.or(opened.base),
            entered: false,
            scratch: opened.scratch,
            asked: false,
            offline: vec![],
            synced: 0,
            mine: 0,
            touched: BTreeMap::new(),
            sun: 0,
            motion: Motion::default(),
            saver: Saver::default(),
            refused: VecDeque::new(),
            recent: VecDeque::new(),
            present: BTreeSet::new(),
            follow: None,
            camera: None,
            peek: None,
            picture: None,
            edited: None,
            subject: None,
            proposal: None,
        });
        if opened.moved {
            self.room.notice = Some(Notice::error(MOVED));
        }
    }

    /// Share the open project.
    fn open_room(&mut self, name: &str, reach: Reach) -> Result<()> {
        self.free_to_move()?;
        if self.files.view.screen != Screen::Editor {
            return Err("Open a project first.".into());
        }
        let name = label(name, NAME).ok_or(NO_NAME)?;
        let outside = reach.host.trim();
        if !outside.is_empty() && !valid_host(outside) {
            return Err(NO_HOST.into());
        }
        let listen = Listen {
            network: reach.network,
            host: outside.into(),
            port: match reach.port {
                0 => rengine_server::PORT,
                port => port,
            },
        };
        let title = self.files.view.name().to_owned();
        let setup = Setup {
            id: Uuid::new_v4(),
            name: title.clone(),
            project: self.project.clone(),
            flames: self.flames.clone(),
            owner: name.clone(),
            key: Key::generate().ok_or_else(|| RoomError::Random.to_string())?,
            files: vec![],
        };
        let shelf = &mut self.room.shelf;
        shelf.index.name = name;
        shelf.index.listen = listen.clone();
        shelf.save();
        let opening = Opening {
            id: setup.id,
            title,
            hosting: true,
            folder: Some(self.files.folder.clone()),
            // Edits from here on join like work that was done without the room.
            base: Some(self.project.clone()),
            cancelled: Arc::default(),
        };
        self.begin(opening, Start::Share(setup, listen));
        Ok(())
    }

    fn join_room(&mut self, link: &str, name: &str) -> Result<()> {
        self.free_to_move()?;
        let name = label(name, NAME).ok_or(NO_NAME)?;
        let invite = Invite::parse(link).map_err(|error| error.to_string())?;
        let shelf = &mut self.room.shelf;
        shelf.refresh();
        shelf.index.name.clone_from(&name);
        shelf.save();
        let id = self.room.entry(invite.address.room);
        if let Some(row) = self.room.shelf.row(id) {
            if row.listen.is_some() {
                return Err(OWN.into());
            }
            return self.return_to_room(id, Some((invite, name)));
        }
        let ticket = Ticket::new(invite, name).ok_or_else(|| RoomError::Random.to_string())?;
        if let Some(Wish::Join(ticket)) = self.postpone(Wish::Join(Box::new(ticket))) {
            self.join(*ticket);
        }
        Ok(())
    }

    fn join(&mut self, ticket: Ticket) {
        let opening = Opening {
            id: self.room.entry(ticket.address.room),
            title: String::new(),
            hosting: false,
            folder: None,
            base: None,
            cancelled: Arc::default(),
        };
        self.begin(opening, Start::Join(ticket));
    }

    fn return_to_room(&mut self, id: Uuid, invite: Option<(Invite, String)>) -> Result<()> {
        self.free_to_move()?;
        let row = self.room.shelf.row(id).cloned().ok_or(UNKNOWN)?;
        let mut invite = invite;
        // Work done without the room is in the local copy, so that one has to be open.
        let mut folder = Some(row.folder.clone());
        if self.files.view.screen != Screen::Editor || !row.shows(&self.files.folder) {
            match self.postpone(Wish::Return(id, invite)) {
                Some(Wish::Return(_, back)) => invite = back,
                _ => return Ok(()),
            }
            if self.open_project(row.folder, None).is_err() {
                // The copy is gone, damaged or was never made. The room has everything.
                folder = None;
            }
        }
        let known = self.room.left.take_if(|(left, _)| *left == id);
        let opening = Opening {
            id,
            title: row.name,
            hosting: row.listen.is_some(),
            folder,
            base: known.map(|(_, project)| project),
            cancelled: Arc::default(),
        };
        let start = Start::Back {
            listen: row.listen,
            invite,
        };
        self.begin(opening, start);
        Ok(())
    }

    /// The invitation can be used up from here on. Then the own key is the only way back, so
    /// store it before anything goes wrong.
    pub(super) fn keep_key(&mut self) {
        let Some(visit) = &self.room.visit else {
            return;
        };
        if visit.host.is_some() || self.room.shelf.row(visit.id).is_some() {
            return;
        }
        let ticket = visit.seat.ticket().clone();
        let row = Row {
            id: visit.id,
            name: ticket.title.clone(),
            role: ticket.role,
            folder: PathBuf::new(),
            listen: None,
            waiting: 0,
        };
        let job = Job::Ticket(visit.place.clone(), Box::new(ticket));
        self.room.shelf.send(job);
        self.room.shelf.remember(row);
    }

    /// Show the project of the room as soon as everything arrived.
    pub(super) fn enter_room(&mut self) {
        let Some(visit) = &mut self.room.visit else {
            return;
        };
        let screen = self.files.view.screen;
        if visit.entered
            || visit.seat.phase() != Phase::Live
            || self.play.is_some()
            || self.studio.active()
            || self.export.exporting()
            || screen == Screen::Confirm
        {
            return;
        }
        let asked = visit.asked;
        match &visit.folder {
            Some(folder) if screen == Screen::Editor && self.files.folder == *folder => {}
            // Another project is open by now.
            Some(_) => return self.part_room(None),
            None => {
                if screen == Screen::Editor && self.unsaved() {
                    if asked {
                        return self.part_room(None);
                    }
                    if let Some(visit) = &mut self.room.visit {
                        visit.asked = true;
                    }
                    self.files.view.screen = Screen::Confirm;
                    return;
                }
                if let Err(why) = self.copy_room() {
                    return self.part_room(Some(why));
                }
            }
        }
        let Some(visit) = &self.room.visit else {
            return;
        };
        let known = visit.base.as_ref();
        let mut offline = known
            .map(|known| diff(known, &self.project))
            .unwrap_or_default();
        let mut message = None;
        if !offline.is_empty() && visit.seat.role() < Role::Editor {
            // Nothing of this can enter the room. It stays in its own project.
            let old = self.files.view.name().to_owned();
            if let Err(why) = self.save_project().map_err(String::from) {
                return self.part_room(Some(why));
            }
            if let Err(why) = self.copy_room() {
                return self.part_room(Some(why));
            }
            offline.clear();
            message = Some(Notice::info(format!(
                "Your own changes stay in the project {old}. The room opened as a new copy."
            )));
        }
        let Some(visit) = &mut self.room.visit else {
            return;
        };
        visit.seat.show(&mut self.project);
        visit.entered = true;
        visit.base = None;
        visit.offline = offline;
        visit.synced = self.project.revision();
        visit.mine = visit.synced;
        self.flames = visit.seat.flames().to_vec();
        self.history = Default::default();
        self.room.left = None;
        self.remember_room();
        self.tidy_selection();
        if !self.room.merging() {
            self.room.saved(&self.files.saved);
        }
        self.message = message.or_else(|| {
            let hosting = self.room.entered().is_some_and(|v| v.host.is_some());
            let text = if hosting {
                "The room is open."
            } else {
                "You are in the room."
            };
            Some(Notice::info(text))
        });
    }

    /// Put the room at the top of the list.
    pub(super) fn remember_room(&mut self) {
        let Some(visit) = self.room.entered() else {
            return;
        };
        let ticket = visit.seat.ticket();
        let row = Row {
            id: visit.id,
            name: ticket.title.clone(),
            role: ticket.role,
            folder: self.files.folder.clone(),
            listen: visit.listen.clone(),
            waiting: 0,
        };
        if self.room.shelf.row(row.id) != Some(&row) {
            self.room.shelf.remember(row);
        }
    }

    /// Make a local project from the one of the room and open it.
    fn copy_room(&mut self) -> Result<()> {
        let Some(visit) = &self.room.visit else {
            return Err(NO_FOLDER.into());
        };
        let parent = self.files.view.parent.clone();
        let folder = free_folder(&parent, &visit.seat.ticket().title);
        let title = folder.file_name().unwrap_or_default();
        let document = Document {
            version: 1,
            id: Some(Uuid::new_v4()),
            name: title.to_string_lossy().into_owned(),
            scene: visit.scratch.clone(),
            flames: visit.seat.flames().to_vec(),
            assets: BTreeMap::new(),
        };
        let bytes = serde_json::to_vec_pretty(&document).map_err(|_| NO_FOLDER)?;
        fs::create_dir_all(&parent).map_err(|_| NO_FOLDER)?;
        fs::create_dir(&folder).map_err(|_| NO_FOLDER)?;
        atomic(&folder.join(SCENE), &bytes, false)?;
        self.open_project(folder.clone(), None)?;
        // The files are not lost, they are on their way.
        self.files.view.missing.clear();
        if let Some(visit) = &mut self.room.visit {
            visit.folder = Some(folder);
            visit.base = None;
        }
        Ok(())
    }

    /// Add work that was done without the room. Whatever others changed in the meantime
    /// stays, and the person decides about these parts afterwards.
    pub(super) fn merge_offline(&mut self) {
        let Some(visit) = self.room.entered_mut() else {
            return;
        };
        let seat = &visit.seat;
        let held = |change: &Change| matches!(change, Change::Object { id, .. } if seat.holder(*id).is_some());
        if visit.offline.is_empty()
            || seat.phase() != Phase::Live
            || seat.role() < Role::Editor
            || seat.waiting() > 0
            || visit.offline.iter().any(held)
        {
            return;
        }
        let changes = std::mem::take(&mut visit.offline);
        let resolved = resolve(&self.project, &changes, Policy::Yield).ok();
        let written = resolved.as_ref().is_some_and(|resolved| {
            resolved.changes.is_empty() || write(&mut self.project, &resolved.changes).is_ok()
        });
        if let Err(why) = visit.seat.push(&mut self.project) {
            visit.offline = changes;
            visit.synced = self.project.revision();
            if why == Blocked::TooLarge {
                // It would never fit, and here it is safe.
                self.part_room(Some(LARGE.into()));
            }
            return;
        }
        visit.synced = self.project.revision();
        visit.mine = visit.synced;
        // First the way back with these edits, then the note that the file has nothing new.
        let ticket = Box::new(visit.seat.ticket().clone());
        let job = Job::Ticket(visit.place.clone(), ticket);
        self.room.shelf.send(job);
        self.room.saved(&self.files.saved);
        let conflicts = match resolved.filter(|_| written) {
            Some(resolved) => resolved.conflicts,
            None => changes
                .iter()
                .map(|change| Conflict {
                    target: change.target(),
                    clash: Clash::InUse,
                    by: None,
                })
                .collect(),
        };
        if conflicts.is_empty() {
            self.message = Some(Notice::info(
                "Your changes from outside the room are part of it now.",
            ));
            return;
        }
        let open: BTreeSet<_> = conflicts.iter().map(|c| &c.target).collect();
        let left = changes.into_iter().filter(|c| open.contains(&c.target()));
        let left: Vec<_> = left.collect();
        if let Some(visit) = self.room.entered_mut() {
            visit.refused.push_back((Edit::new(left), conflicts));
        }
    }

    /// The local copy of someone else's project is saved without a question.
    pub(crate) fn keep_copy(&mut self) {
        let guest = |visit: &Visit| visit.host.is_none();
        if self.room.entered().is_some_and(guest) && self.unsaved() {
            let message = self.message.take();
            let _ = self.save_project();
            self.message = message;
        }
    }

    /// End the visit. The project stays open as a local one.
    pub(crate) fn part_room(&mut self, why: Option<String>) {
        if let Some(opening) = self.room.opening.take() {
            opening.cancelled.store(true, Ordering::Release);
            self.room.stay_outside(opening.id, opening.base);
        }
        if self.room.shared() {
            if let Some(visit) = self.room.entered_mut() {
                let _ = visit.seat.push(&mut self.project);
            }
            if !self.room.merging() {
                self.keep_copy();
            }
            self.message = None;
        }
        let Some(mut visit) = self.room.visit.take() else {
            return;
        };
        if visit.entered {
            self.room.left = Some((visit.id, self.project.clone()));
            // Work that could not join yet stays in the local project.
            let offline = std::mem::take(&mut visit.offline);
            if let Ok(resolved) = resolve(&self.project, &offline, Policy::Force)
                && !resolved.changes.is_empty()
            {
                let _ = write(&mut self.project, &resolved.changes);
            }
            if !self.studio.keep_proposal(&self.project) {
                self.outdate_proposal();
            }
        } else if visit.folder.as_ref() == Some(&self.files.folder) {
            self.room.stay_outside(visit.id, visit.base.take());
        }
        self.room.part(visit);
        if let Some(why) = why {
            self.explain(why);
        }
    }

    /// The connection will not come back by itself.
    pub(super) fn end_visit(&mut self, end: Option<End>) {
        let Some(id) = self.room.visit.as_ref().map(|visit| visit.id) else {
            return;
        };
        self.part_room(Some(end.map_or_else(|| MISMATCH.into(), reason)));
        if end == Some(End::Denied(Denial::Removed)) {
            // The key is worthless now. The local copy of the project stays.
            self.room.forget(id);
        }
    }

    /// Open another scene without an entry in the history.
    pub(super) fn open_scene(&mut self, name: &str) -> bool {
        if self.project.active_scene() == name {
            return true;
        }
        let command = SceneCommand::Open(name.into());
        let opened = self.project.edit(&[SceneOp::Scene { command }]).is_ok();
        if opened {
            self.tidy_selection();
        }
        opened
    }

    /// Selected objects can disappear because of others.
    pub(super) fn tidy_selection(&mut self) {
        let objects = self.project.entities();
        self.selected = self.selected.filter(|id| objects.contains_key(id));
        self.files.view.extra.retain(|id| objects.contains_key(id));
        if self.selected.is_none() {
            self.selected = self.files.view.extra.pop_first();
        }
    }
}
