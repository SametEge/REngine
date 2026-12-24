//! Exchange with the room in every frame: news before the panels are drawn, own work after
//! all actions of the frame.

use rengine_collab::{change::Clash::Fields, depot::DepotError, message::MAX_PREVIEW};
use rengine_core::SceneError;

use super::*;

/// Pictures are only useful while someone can see them.
fn within(point: glam::Vec3) -> bool {
    point.abs().max_element() < 200_000.
}

impl Room {
    fn name(&self, who: Uuid) -> String {
        self.visit
            .as_ref()
            .and_then(|visit| visit.seat.person(who))
            .map_or_else(|| "Someone".into(), |person| person.name.clone())
    }

    /// Everything that arrived since the last frame, already applied to the project.
    fn listen(&mut self, project: &mut ProjectSnapshot) -> Vec<News> {
        let mut news = vec![];
        if let Some(visit) = &mut self.visit {
            let project = if visit.entered {
                project
            } else {
                &mut visit.scratch
            };
            while let Some(item) = visit.seat.pull(project) {
                news.push(item);
            }
            if visit.entered {
                visit.synced = project.revision();
            }
        }
        news
    }

    /// Objects that others move right now.
    fn taken(&self) -> BTreeSet<EntityUid> {
        let held = self.entered().map(|visit| visit.seat.held());
        held.into_iter()
            .flat_map(BTreeMap::values)
            .flatten()
            .copied()
            .collect()
    }

    /// Store the way back when enough happened and the last copy is written.
    fn keep_ticket(&mut self) {
        if self.shelf.busy() {
            return;
        }
        let now = Instant::now();
        let ticket = self.entered_mut().and_then(|visit| {
            let ticket = visit.seat.ticket();
            let due = visit.saver.due(ticket, now);
            due.then(|| Job::Ticket(visit.place.clone(), Box::new(ticket.clone())))
        });
        if let Some(job) = ticket {
            self.shelf.send(job);
        }
    }
}

impl EditorSession {
    /// Take in what happened in the room, before anything else in a frame uses the project.
    pub(crate) fn poll_room(&mut self, dt: f32) {
        self.poll_shelf();
        self.grant_wish();
        if self.room.shared() && matches!(self.files.view.screen, Screen::Center | Screen::Welcome)
        {
            self.part_room(None);
        }
        if self.room.visit.is_some() {
            self.send_edits();
            let drawn = self.room.poses(&self.project);
            let news = self.room.listen(&mut self.project);
            if !news.is_empty() {
                self.tidy_selection();
            }
            for item in news {
                self.hear(item, &drawn);
            }
            self.enter_room();
            self.merge_offline();
            self.exchange_files();
            self.animate(dt);
        }
        // Play keeps an older camera, so these follow the room in every frame.
        self.camera.look_only = self.room.view_only();
        self.camera.taken = self.room.taken();
        self.show_room();
    }

    /// Tell the room what this person did. `moving` is a drag that is not finished.
    pub(crate) fn sync_room(&mut self, moving: Option<(EntityUid, Transform)>) {
        if !self.room.shared() {
            return;
        }
        self.send_edits();
        let poses: Vec<_> = self
            .own_poses(moving)
            .into_iter()
            .filter(|(id, _)| self.project.entities().contains_key(id))
            .collect();
        if let Some(visit) = self.room.entered_mut() {
            let held = poses.iter().map(|(id, _)| *id).collect();
            visit.seat.hold(held, Instant::now());
        }
        self.show_proposal();
        self.present(poses);
        self.room.keep_ticket();
    }

    fn send_edits(&mut self) {
        let Some(visit) = self.room.entered_mut() else {
            return;
        };
        if self.project.revision() != visit.synced {
            visit.mine = self.project.revision();
        }
        let sent = visit.seat.push(&mut self.project);
        visit.synced = self.project.revision();
        // In a room everyone has a history of their own edits.
        self.history = Default::default();
        match sent {
            Ok(false) => {}
            Ok(true) => {
                visit.edited = Some(Instant::now());
                let me = visit.seat.me();
                let changes = visit.seat.past().next(false).unwrap_or_default();
                let entry = entry(me, changes);
                visit.note(entry);
            }
            Err(why) => {
                visit.mine = visit.synced;
                self.tidy_selection();
                self.blocked(why);
            }
        }
    }

    /// Explain why an edit is gone again.
    pub(super) fn blocked(&mut self, why: Blocked) {
        self.message = Some(Notice::error(self.obstacle(why)));
    }

    fn obstacle(&self, why: Blocked) -> String {
        match why {
            Blocked::ReadOnly => VIEWER.into(),
            Blocked::Held { object, by } => self.busy_object(object, by),
            Blocked::Full => {
                "Too many edits wait for the connection. Continue when the room is back.".into()
            }
            Blocked::TooLarge => "This edit is too large for the room.".into(),
        }
    }

    fn busy_object(&self, object: EntityUid, by: Uuid) -> String {
        let name = self.room.name(by);
        let object = self.project.entities().get(&object);
        match object {
            Some(object) => format!("{name} is moving {} right now.", leaf(&object.name)),
            None => format!("{name} is moving this object right now."),
        }
    }

    fn hear(&mut self, news: News, drawn: &BTreeMap<EntityUid, Transform>) {
        let revision = self.project.revision();
        let scene = self.project.active_scene().to_owned();
        let Some(visit) = &mut self.room.visit else {
            return;
        };
        match news {
            News::Phase(Phase::Ended(end)) => self.end_visit(Some(end)),
            News::Phase(Phase::Mismatch) => self.end_visit(None),
            News::Phase(Phase::Live) => {
                // The room forgot everything short-lived about this person.
                visit.picture = None;
                if let Some(proposal) = &mut visit.proposal {
                    proposal.sent = false;
                }
                let me = visit.seat.me();
                let people = visit.seat.people().iter();
                let here = people.filter(|p| p.online && p.id != me);
                visit.present = here.map(|p| p.id).collect();
            }
            News::Phase(_) => {
                visit.motion.clear();
                visit.follow = None;
                visit.peek = None;
            }
            News::People => self.meet(),
            News::Changed { by, changes } => {
                let foreign = by != visit.seat.me();
                if visit.entered {
                    visit.motion.changed(by, foreign, &scene, &changes, drawn);
                }
                if foreign {
                    for change in &changes {
                        match change {
                            Change::Object { id, .. } | Change::Resource { id, .. } => {
                                visit.touched.insert(*id, revision);
                            }
                            Change::Light { scene: place, .. } if *place == scene => {
                                visit.sun = revision;
                            }
                            _ => {}
                        }
                    }
                    let entry = entry(by, &changes);
                    visit.note(entry);
                }
                self.renew_proposal();
            }
            News::Rebuilt => self.renew_proposal(),
            News::Refused { edit, why } => match why {
                Refusal::Conflict(conflicts) => visit.refused.push_back((edit, conflicts)),
                Refusal::Held { object, by } => {
                    let text = self.busy_object(object, by);
                    self.message = Some(Notice::error(text));
                }
                Refusal::ReadOnly => self.blocked(Blocked::ReadOnly),
                Refusal::Limit => {
                    self.message = Some(Notice::error(
                        "The room does not accept more objects or files.",
                    ));
                }
                Refusal::Storage => {
                    self.message = Some(Notice::error(
                        "The room could not store this edit. The disk of its owner may be full.",
                    ));
                }
                Refusal::Invalid => {
                    self.message = Some(Notice::error("The room did not accept this edit."));
                }
            },
            News::HoldRefused { by } => {
                let object = self.dragged.map(|(id, _)| id);
                let text = match object {
                    Some(object) => self.busy_object(object, by),
                    None => format!("{} is moving this object right now.", self.room.name(by)),
                };
                self.message = Some(Notice::error(text));
            }
            News::Preview { who } => {
                if visit.peek == Some(who) && !visit.seat.previews().contains_key(&who) {
                    visit.peek = None;
                }
            }
            News::Ready(digest) => visit.exchange.arrived(digest),
            News::NotReady(digest, error) => {
                visit.exchange.failed(digest, error == DepotError::Missing);
                self.message = Some(Notice::error(error.to_string()));
            }
            News::Delivered(file) => visit.exchange.delivered(file.id),
            News::NoSpace(file) => {
                visit.exchange.refused(file.id);
                let resources = self.project.resources().values();
                let mut files = resources.filter(|r| r.source == file.id);
                let name = files.next().map_or("a model", |r| r.name.as_str());
                self.message = Some(Notice::error(format!(
                    "The room has no space for {name}. The others see a box instead."
                )));
            }
            News::File(file) => visit.exchange.announced(file.digest),
            News::Files => visit.exchange.listed(visit.seat.files(), true),
            News::Entered => {
                visit.exchange.listed(visit.seat.files(), false);
                self.keep_key();
            }
            News::Held => {}
        }
    }

    /// Announce arrivals and new permissions.
    fn meet(&mut self) {
        let known = self.room.entered().map(|visit| visit.present.clone());
        let Some((visit, known)) = self.room.entered_mut().zip(known) else {
            return;
        };
        let me = visit.seat.me();
        let people = visit.seat.people().iter();
        let here: BTreeSet<_> = people
            .filter(|p| p.online && p.id != me)
            .map(|p| p.id)
            .collect();
        let role = visit.seat.role();
        let before = self
            .room
            .shelf
            .row(self.room.visit.as_ref().map_or(Uuid::nil(), |v| v.id));
        let text = match before.map(|row| row.role) {
            Some(old) if old < Role::Editor && role >= Role::Editor => {
                Some("The owner lets you edit now.".into())
            }
            Some(old) if old >= Role::Editor && role < Role::Editor => {
                Some("You can only look around in this room now.".into())
            }
            _ => None,
        };
        let text = text.or_else(|| {
            let name = |id: Option<&Uuid>| id.map(|id| self.room.name(*id));
            let joined = name(here.difference(&known).next());
            let left = || name(known.difference(&here).next());
            joined
                .map(|name| format!("{name} joined the room."))
                .or_else(|| Some(format!("{} left the room.", left()?)))
        });
        if let Some(visit) = self.room.entered_mut() {
            visit.present = here;
            let seat = &visit.seat;
            if visit
                .follow
                .is_some_and(|who| !seat.seen().contains_key(&who))
            {
                visit.follow = None;
            }
        }
        if let Some(text) = text {
            self.message = Some(Notice::info(text));
        }
        self.remember_room();
    }

    fn exchange_files(&mut self) {
        let Some(visit) = self.room.entered_mut() else {
            return;
        };
        let exchange = &mut visit.exchange;
        let (usable, problem) = exchange.poll(&mut self.library, &mut self.studio);
        if visit.seat.phase() == Phase::Live
            && exchange.compare(&visit.seat, &self.project, &self.library, &self.studio)
        {
            // Files that are on their way or arrived are not missing. The others are.
            let source = |id: &EntityUid| rengine_game::source(&self.project, *id);
            let missing = &mut self.files.view.missing;
            missing.retain(|id| !exchange.coming.contains(&source(id)));
            for id in &exchange.lost {
                let catalog = self.project.resources().iter();
                let users = catalog.filter(|(_, r)| r.source == *id);
                let mut users: Vec<_> = users.map(|(id, _)| *id).collect();
                if users.is_empty() {
                    // A generated model has no entry in the library.
                    users.push(*id);
                }
                users.retain(|id| !missing.contains(id));
                missing.append(&mut users);
            }
        }
        if !usable.is_empty() {
            let source = |id: &EntityUid| rengine_game::source(&self.project, *id);
            let missing = &mut self.files.view.missing;
            missing.retain(|id| !usable.contains(&source(id)));
            self.files.view.thumbs = self.library.thumbs.clone();
        }
        if let Some(problem) = problem {
            self.message = Some(Notice::error(problem));
        }
    }

    /// Continue all movements that others caused.
    fn animate(&mut self, dt: f32) {
        let scene = self.project.active_scene().to_owned();
        let Some(visit) = self.room.entered_mut() else {
            return;
        };
        let seen = visit.seat.seen().iter();
        let seen = seen.map(|(who, seen)| (*who, &seen.presence));
        let place = |id| self.project.entities().get(&id).map(|d| d.transform);
        visit.motion.advance(dt, &scene, seen, place);
        self.move_camera();
    }

    fn move_camera(&mut self) {
        let Some(visit) = self.room.entered_mut() else {
            return;
        };
        if visit.follow.is_none() && !visit.motion.traveling() {
            visit.camera = None;
            return;
        }
        let moved = visit.camera.is_some_and(|view| view != self.camera.view);
        if moved || self.play.is_some() || self.camera.fly {
            // The person took over.
            visit.follow = None;
            visit.camera = None;
            visit.motion.stay();
            return;
        }
        let guide = visit.follow;
        let seen = guide.and_then(|who| visit.seat.seen().get(&who));
        let scene = seen.map(|seen| seen.presence.scene.clone());
        if let Some(scene) = scene.filter(|scene| *scene != self.project.active_scene()) {
            if self.studio.active() {
                // The request and its proposal belong to the scene that is open now.
                visit.follow = None;
                visit.camera = None;
                visit.motion.stay();
                self.message = Some(Notice::info(
                    "Following stopped. Your AI request belongs to this scene.",
                ));
                return;
            }
            self.open_scene(&scene);
        }
        let Some(visit) = self.room.entered_mut() else {
            return;
        };
        let goal = guide.and_then(|who| visit.motion.person(who)?.view());
        let view = if visit.motion.traveling() {
            visit.motion.camera(goal)
        } else {
            goal
        };
        if let Some(view) = view {
            self.camera.view = view;
            visit.camera = Some(view);
        }
    }

    /// Move the camera to the place of someone else.
    pub(super) fn go_to(&mut self, who: Uuid) {
        let Some(visit) = self.room.entered() else {
            return;
        };
        let Some(seen) = visit.seat.seen().get(&who) else {
            return;
        };
        let presence = seen.presence.clone();
        // A running AI request belongs to the scene that is open now.
        let leaves = presence.scene != self.project.active_scene();
        if self.play.is_some() || self.studio.preview().is_some() || leaves && self.studio.active()
        {
            self.message = Some(Notice::error(BUSY));
            return;
        }
        if !self.open_scene(&presence.scene) {
            return;
        }
        let from = self.camera.view;
        if let Some(visit) = self.room.entered_mut()
            && let Some(to) = motion::Shown::new(&presence).view()
        {
            visit.motion.travel(from, to);
            visit.camera = Some(from);
        }
    }

    pub(super) fn follow(&mut self, who: Option<Uuid>) {
        if let Some(who) = who {
            self.go_to(who);
        }
        if let Some(visit) = self.room.entered_mut() {
            visit.follow = who.filter(|_| visit.motion.traveling());
            if who.is_none() {
                visit.motion.stay();
            }
        }
    }

    /// Decide about an own edit that did not fit newer work of someone else.
    pub(super) fn settle(&mut self, mine: bool) {
        let Some(visit) = self.room.entered_mut() else {
            return;
        };
        let Some((edit, conflicts)) = visit.refused.pop_front() else {
            return;
        };
        if !mine {
            return;
        }
        let result = visit.seat.insist(&mut self.project, &edit);
        visit.synced = self.project.revision();
        visit.mine = visit.synced;
        match result {
            Ok(true) => {
                visit.edited = Some(Instant::now());
                let me = visit.seat.me();
                let entry = entry(me, visit.seat.past().next(false).unwrap_or_default());
                visit.note(entry);
                self.tidy_selection();
                self.insisted(edit.id);
                self.message = Some(Notice::info("Your version is in the project now."));
            }
            Ok(false) => {
                self.message = Some(Notice::error(
                    "This edit no longer fits the project, so nothing changed.",
                ));
            }
            Err(why) => {
                visit.refused.push_front((edit, conflicts));
                self.blocked(why);
            }
        }
    }

    /// Undo or redo an own edit. Newer work of others stays.
    pub(crate) fn step_in_room(&mut self, redo: bool) {
        self.send_edits();
        let Some(visit) = self.room.entered_mut() else {
            return;
        };
        let undone = visit.seat.step(&mut self.project, redo);
        visit.synced = self.project.revision();
        visit.mine = visit.synced;
        let undone = match undone {
            Ok(Some(undone)) => undone,
            Ok(None) => return,
            Err(why) => return self.blocked(why),
        };
        visit.edited = Some(Instant::now());
        let me = visit.seat.me();
        visit.note(entry(me, &undone.changes));
        // Show what happened, also in another scene.
        let place = undone.changes.iter().find_map(|change| match change {
            Change::Object {
                scene, id, after, ..
            } => Some((scene.clone(), after.is_some().then_some(*id))),
            Change::Light { scene, .. } => Some((scene.clone(), None)),
            _ => None,
        });
        self.files.view.extra.clear();
        if let Some((scene, object)) = place {
            self.open_scene(&scene);
            self.selected = object;
        }
        self.tidy_selection();
        let text = match undone.kept.first() {
            Some(conflict) => {
                let mut item = title(&conflict.target, &[], &self.project);
                if item.is_empty() {
                    item.push_str("this object");
                }
                let who = self.last_author(&conflict.target);
                if undone.changes.is_empty() {
                    format!("{who} changed {item} after you, so nothing was undone.")
                } else {
                    format!("{who} changed {item} after you. That part stays.")
                }
            }
            None if redo => "Edit restored.".into(),
            None => "Edit undone.".into(),
        };
        // An older "Undo is available" would contradict this.
        self.studio.view.message.clear();
        self.studio.view.account_feedback = false;
        self.studio.view.error = false;
        if !self.studio.view.chat.is_empty() {
            self.studio.record_tool("History", &text, vec![]);
        }
        self.message = Some(Notice::info(text));
    }

    fn last_author(&self, target: &Target) -> String {
        let author = self.room.entered().and_then(|visit| {
            let me = visit.seat.me();
            let mut foreign = visit.recent.iter().filter(|entry| entry.who != me);
            foreign.find(|entry| entry.targets.contains(target))
        });
        author.map_or_else(|| "Someone".into(), |entry| self.room.name(entry.who))
    }

    /// Show the others the own AI proposal, or that it is gone.
    pub(crate) fn show_proposal(&mut self) {
        let share = self.room.shelf.index.share_previews;
        let Some(visit) = self.room.entered_mut() else {
            return;
        };
        match self.studio.proposal() {
            Some((id, project)) => {
                if visit.proposal.as_ref().is_none_or(|p| p.id != id) {
                    visit.proposal = Some(Proposal {
                        id,
                        changes: diff(&self.project, project),
                        sent: false,
                    });
                }
                if let Some(proposal) = &mut visit.proposal
                    && share
                    && !proposal.sent
                    && visit.seat.phase() == Phase::Live
                {
                    let shown = proposal.changes.iter().take(MAX_PREVIEW).cloned();
                    visit.seat.preview(Some(shown.collect()));
                    proposal.sent = true;
                }
            }
            None => {
                if visit.proposal.take().is_some_and(|proposal| proposal.sent) {
                    visit.seat.preview(None);
                }
            }
        }
    }

    /// Others changed the project below a visible proposal. Show it on top of their work.
    fn renew_proposal(&mut self) {
        let Some(visit) = self.room.entered() else {
            return;
        };
        let (Some(proposal), Some((id, _))) = (&visit.proposal, self.studio.proposal()) else {
            return;
        };
        let resolved = resolve(&self.project, &proposal.changes, Policy::Yield);
        let mut project = self.project.clone();
        let fits = resolved.is_ok_and(|resolved| {
            !resolved.changes.is_empty() && write(&mut project, &resolved.changes).is_ok()
        });
        if fits && proposal.id == id {
            self.studio.renew_proposal(project);
        } else {
            self.outdate_proposal();
        }
    }

    /// Why the room would not take the own proposal right now.
    pub(crate) fn proposal_blocked(&self) -> Option<String> {
        let visit = self.room.entered()?;
        self.studio.proposal()?;
        if visit.seat.role() < Role::Editor {
            return Some(VIEWER.into());
        }
        let changes = &visit.proposal.as_ref()?.changes;
        let why = visit.seat.refuses(changes)?;
        Some(self.obstacle(why))
    }

    /// Apply an approved proposal. Only fields that nobody else changed since it was made
    /// are replaced. For the others, the person decides on a card.
    pub(crate) fn apply_in_room(
        &mut self,
        id: Uuid,
        selection: Option<EntityUid>,
    ) -> Option<Result<(), SceneError>> {
        let visit = self.room.entered_mut()?;
        let proposal = visit.proposal.as_ref().filter(|p| p.id == id)?;
        let changes = proposal.changes.clone();
        let result = match resolve(&self.project, &changes, Policy::Strict) {
            Ok(resolved) if resolved.changes.is_empty() => Ok(()),
            Ok(resolved) => write(&mut self.project, &resolved.changes),
            Err(refusal) => {
                if let Refusal::Conflict(conflicts) = refusal {
                    // Whoever proposed it can ask for the answer under the same identity.
                    visit.refused.push_back((Edit { id, changes }, conflicts));
                }
                Err(SceneError::Conflict)
            }
        };
        if result.is_ok() {
            let objects = self.project.entities();
            self.selected = selection.filter(|id| objects.contains_key(id));
            self.files.view.extra.clear();
        }
        Some(result)
    }

    /// What this person does right now, and the object an AI request is about.
    fn activity(&self, moving: bool) -> (Activity, Option<String>) {
        let Some(visit) = self.room.entered() else {
            return Default::default();
        };
        let share = self.room.shelf.index.share_previews;
        if self.play.is_some() {
            return (Activity::Playing, None);
        }
        if self.studio.preview().is_some() {
            let changes = visit.proposal.iter().flat_map(|p| &p.changes);
            let entry = entry(Uuid::nil(), &changes.cloned().collect::<Vec<_>>());
            // One name out of several objects would only point at a random one.
            let entry = entry.filter(|entry| entry.alone && share);
            let subject = entry.map(|entry| entry.name);
            return (Activity::Ai(AiStage::Review), subject);
        }
        if let Some(subject) = &visit.subject {
            let subject = subject.clone().filter(|_| share);
            return (Activity::Ai(AiStage::Working), subject);
        }
        let edited = visit.edited.is_some_and(|at| at.elapsed() < FRESH);
        let files = &self.files.view;
        let activity = if moving {
            Activity::Moving
        } else if files.importing && !files.choosing {
            Activity::Importing
        } else if edited {
            Activity::Editing
        } else {
            Activity::Looking
        };
        (activity, None)
    }

    /// Name of the object that the next AI request is about.
    fn ai_subject(&self) -> Option<String> {
        let attached = self.files.view.attachment;
        let file = attached.and_then(|id| self.project.resources().get(&id));
        let object = self
            .selected
            .and_then(|id| self.project.entities().get(&id));
        let name = file
            .map(|file| file.name.clone())
            .or_else(|| object.map(|object| leaf(&object.name)))?;
        let name: String = name.chars().take(64).collect();
        (!name.trim().is_empty()).then(|| name.trim().to_owned())
    }

    /// Show the others where this person is and what they do.
    fn present(&mut self, mut moving: Vec<(EntityUid, Transform)>) {
        let view = &self.studio.view;
        let working = view.busy && !view.account_feedback;
        let started = working.then(|| self.ai_subject());
        let Some(visit) = self.room.entered_mut() else {
            return;
        };
        match started {
            None => visit.subject = None,
            // The selection can change while the request runs.
            Some(subject) => {
                visit.subject.get_or_insert(subject);
            }
        }
        let now = Instant::now();
        let last = visit.picture.as_ref();
        if visit.seat.phase() != Phase::Live
            || last.is_some_and(|(at, _)| now.duration_since(*at) < PICTURE)
        {
            return;
        }
        let (activity, subject) = self.activity(!moving.is_empty());
        moving.truncate(MAX_MOVING);
        let camera = &self.camera.view;
        let cursor = self
            .room
            .pointer
            .filter(|_| self.files.view.screen == Screen::Editor)
            .and_then(|(rect, pos)| self.camera.surface(rect, pos, &self.project))
            .map(|(_, point)| point)
            .filter(|point| within(*point));
        if !within(camera.eye()) || !within(camera.pivot) {
            return;
        }
        let chosen = self.selected.iter().chain(&self.files.view.extra);
        let presence = Presence {
            scene: self.project.active_scene().into(),
            eye: camera.eye().to_array(),
            target: camera.pivot.to_array(),
            cursor: cursor.map(|point| point.to_array()),
            selection: chosen.take(MAX_SELECTION).copied().collect(),
            moving,
            activity,
            subject: subject.map(|name| name.chars().take(64).collect()),
        };
        let Some(visit) = self.room.entered_mut() else {
            return;
        };
        if visit
            .picture
            .as_ref()
            .is_none_or(|(_, old)| *old != presence)
        {
            visit.seat.present(&presence);
            visit.picture = Some((now, presence));
        }
    }
}

impl Visit {
    /// Add an edit to the list of latest changes. Repeated small steps count as one.
    fn note(&mut self, entry: Option<Entry>) {
        let Some(entry) = entry else {
            return;
        };
        if let Some(last) = self.recent.front_mut()
            && last.who == entry.who
            && last.what == entry.what
            && last.targets == entry.targets
            && entry.at.duration_since(last.at) < Duration::from_secs(20)
        {
            last.at = entry.at;
            last.name = entry.name;
            return;
        }
        self.recent.push_front(entry);
        self.recent.truncate(RECENT);
    }
}

/// Fields that stand in the way, for a person.
pub(super) fn why(clash: &Clash) -> Why {
    match clash {
        Fields(fields) => Why::Fields(fields.clone()),
        Clash::Gone => Why::Gone,
        Clash::Exists => Why::Exists,
        Clash::InUse => Why::InUse,
        Clash::Locked => Why::Locked,
    }
}
