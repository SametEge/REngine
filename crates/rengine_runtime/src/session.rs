use std::{
    collections::{BTreeMap, BTreeSet},
    time::Duration,
};

use glam::Vec3;
use rengine_audio::ClipPool;
use rengine_core::{
    Components, EntityUid, OpBatch, ProjectSnapshot, SceneEntity, SceneError, SceneOp, Shape,
    Transform,
};
use rengine_game::{Game, Player, View, course::Round, half_size};
use rengine_physics::PhysicsWorld;
use rengine_render::Instance;
use rengine_ui::{Action, Host, Notice};

use crate::{
    EditorError, history::History, interaction::Camera, library::Target, starter, studio::Studio,
};

/// Disposable state for one local playtest. Authoring operations never target this world.
pub struct PlaySession {
    /// The running scene, instantiated from a committed revision.
    pub game: Game,
    /// Local physics storage reserved for simulated bodies.
    pub physics: PhysicsWorld,
    /// Local decoded clips.
    pub clips: ClipPool,
    _playback: Option<rengine_audio::Playback>,
    restore_camera: Camera,
    /// Time in the game.
    pub(super) elapsed: Duration,
}

/// The authoring project and optional local services outlive window recreation.
pub struct EditorSession {
    /// Current committed authoring model.
    pub project: ProjectSnapshot,
    /// Local Play state. Absent while editing.
    pub play: Option<PlaySession>,
    pub(super) library: crate::library::Library,
    pub(super) history: History,
    pub(super) studio: Studio,
    pub(super) selected: Option<EntityUid>,
    pub(super) camera: Camera,
    pub(super) grid: bool,
    pub(super) message: Option<Notice>,
    /// Surface below the pointer when the viewport menu was opened.
    pub(super) menu_point: Option<Vec3>,
    /// Pose of an unfinished drag in the viewport, for the numbers in the inspector.
    pub(super) dragged: Option<(EntityUid, Transform)>,
    /// The visible preview comes from an offline chat instruction.
    pub(super) local_review: bool,
    /// Shared editing of the open project.
    pub(super) room: crate::room::Room,
    /// Owner of system dialogs.
    #[cfg(windows)]
    pub(super) window: Option<std::sync::Arc<winit::window::Window>>,
    pub(super) files: crate::projects::Projects,
    pub(super) export: crate::export::Exporter,
    pub(super) flames: Vec<EntityUid>,
    pub(super) clipboard: Vec<(EntityUid, SceneEntity)>,
    pub(super) bridge: crate::bridge::Bridge,
}

fn instance(data: &SceneEntity, selected: bool) -> Instance {
    Instance {
        texture: data.components.texture,
        shape: data.shape,
        transform: data.transform,
        color: data.color,
        selected,
    }
}

/// Continue the number at the end of a taken name and keep it within 64 characters.
fn next_name(wanted: &str, taken: impl Fn(&str) -> bool) -> String {
    let wanted: String = wanted.chars().take(64).collect();
    if !taken(&wanted) {
        return wanted;
    }
    let (stem, first, width) = match wanted.rsplit_once(' ') {
        Some((stem, digits))
            if !stem.trim().is_empty()
                && digits.len() <= 6
                && digits.bytes().all(|b| b.is_ascii_digit()) =>
        {
            (stem, digits.parse().unwrap_or(1), digits.len())
        }
        _ => (wanted.as_str(), 1_u32, 1),
    };
    (first + 1..)
        .map(|n| {
            let end = format!(" {n:0width$}");
            let stem: String = stem.chars().take(64 - end.len()).collect();
            stem + &end
        })
        .find(|name| !taken(name))
        .unwrap_or(wanted)
}

impl EditorSession {
    /// Open a new in-memory copy of Pine Ridge.
    pub fn starter() -> Result<Self, SceneError> {
        let initial = starter::build()?;
        Ok(Self {
            project: initial.project,
            play: None,
            library: Default::default(),
            history: History::default(),
            studio: Studio::default(),
            selected: Some(initial.selected),
            camera: Camera::default(),
            grid: true,
            message: None,
            menu_point: None,
            dragged: None,
            local_review: false,
            room: Default::default(),
            #[cfg(windows)]
            window: None,
            files: Default::default(),
            export: Default::default(),
            flames: initial.flames,
            clipboard: vec![],
            bridge: Default::default(),
        })
    }

    /// Language of the interface, also used for the names of new objects.
    pub(super) fn turkish(&self) -> bool {
        self.studio.view.settings.user.turkish
    }

    pub(super) fn commit(&mut self, op: SceneOp) -> Result<(), SceneError> {
        self.history
            .commit(&mut self.project, self.selected, vec![op])?;
        if !self.studio.models.is_empty() {
            self.prune_models();
        }
        Ok(())
    }

    pub(super) fn apply_proposal(
        &mut self,
        batch: &OpBatch,
        selection: Option<EntityUid>,
    ) -> Result<(), SceneError> {
        if let Some(result) = self.apply_in_room(batch.batch_id, selection) {
            return result;
        }
        self.history
            .record(&mut self.project, self.selected, batch)?;
        self.selected = selection.filter(|id| self.project.entities().contains_key(id));
        self.files.view.extra.clear();
        Ok(())
    }

    pub(super) fn visible_scene(&self) -> &ProjectSnapshot {
        self.studio.preview().unwrap_or(&self.project)
    }

    pub(super) fn visible_selection(&self) -> Option<EntityUid> {
        if self.studio.preview().is_some() {
            self.studio.preview_selection()
        } else {
            self.selected
        }
    }

    /// View with which the running game or the open scene begins.
    pub(crate) fn first_view(&self) -> View {
        let game = self.play.as_ref().and_then(|play| play.game.start_view());
        game.unwrap_or_else(|| match Round::from_scene(&self.project) {
            Some(_) => View::course(),
            None => View::default(),
        })
    }

    fn toggle_play(&mut self) -> Result<(), EditorError> {
        self.camera.fly = false;
        self.follow_play();
        if let Some(play) = self.play.take() {
            self.studio.view.controlling_player = false;
            self.camera = play.restore_camera;
            return Ok(());
        }
        let game = Game::new(&self.project, &self.flames, self.selected, |mesh| {
            self.studio.models.get(&mesh).is_some_and(|m| m.playable())
        })?;
        self.studio.view.controlling_player = game.player().is_some();
        let restore_camera = self.camera.clone();
        if let Some(view) = game.start_view() {
            self.camera = Camera::at(view);
        }
        let mut playback = None;
        for r in rengine_game::sounds(&self.project) {
            if let Some(clip) = self.library.clips.get(&r.source) {
                if playback.is_none() {
                    playback = rengine_audio::Playback::start();
                }
                if !playback
                    .as_mut()
                    .is_some_and(|p| p.play(clip, r.gain_db, r.looped))
                {
                    self.message = Some(Notice::error(
                        "Could not open the audio output, or too many clips are playing.",
                    ));
                    break;
                }
            }
        }
        self.play = Some(PlaySession {
            _playback: playback,
            game,
            physics: PhysicsWorld::default(),
            clips: ClipPool::new()?,
            restore_camera,
            elapsed: Duration::ZERO,
        });
        Ok(())
    }

    pub(super) fn action(&mut self, action: Action) -> Result<(), EditorError> {
        self.message = None;
        if self.studio.preview().is_some()
            && !matches!(
                action,
                Action::ResetCamera | Action::ToggleGrid | Action::Focus(_)
            )
        {
            return Ok(());
        }
        match action {
            Action::TogglePlay if self.studio.active() => {
                self.message = Some(Notice::error(
                    "Finish or dismiss the current request before Play.",
                ))
            }
            Action::TogglePlay => self.toggle_play()?,
            Action::Tool(t, l, s) => {
                self.camera.tool = t;
                self.camera.local = l;
                self.camera.snap = s;
            }
            Action::ToggleGrid => self.grid = !self.grid,
            Action::ResetCamera => self.camera.reset(self.first_view()),
            Action::Focus(id) => {
                if let Some(t) = self.framed(id) {
                    self.camera.focus(&t);
                }
            }
            Action::Fly => self.camera.fly = !self.camera.fly,
            Action::Extend(id) => {
                if !self.project.entities().contains_key(&id) {
                    return Err(SceneError::MissingEntity.into());
                }
                if let Some(old) = self.selected
                    && old != id
                {
                    self.files.view.extra.insert(old);
                }
                self.files.view.extra.remove(&id);
                self.selected = Some(id);
            }
            Action::Toggle(id) => {
                if self.selected == Some(id) {
                    self.selected = self.files.view.extra.pop_last();
                } else if !self.files.view.extra.remove(&id) {
                    self.action(Action::Extend(id))?;
                }
            }
            Action::Select(selection) => {
                self.files.view.extra.clear();
                self.selected = selection.filter(|id| self.project.entities().contains_key(id))
            }
            _ if self.play.is_some() => return Ok(()),
            _ if self.room.view_only() && !crate::room::harmless(&action) => {
                self.message = Some(Notice::error(crate::room::VIEWER));
            }
            Action::Undo | Action::Redo if self.room.shared() => {
                self.step_in_room(action == Action::Redo);
            }
            Action::Scene(command) => {
                let prev = self.project.active_scene().to_owned();
                self.commit(SceneOp::Scene { command })?;
                if self.project.active_scene() != prev {
                    self.selected = None;
                    self.files.view.extra.clear();
                }
            }
            Action::Edit(entity, data) => self.commit(SceneOp::Replace { entity, data })?,
            Action::Sun(lighting) => self.commit(SceneOp::SetLighting { lighting })?,
            Action::Create(host) => {
                let data = self.host_object(host);
                self.insert(data)?;
            }
            Action::Parent(id, parent) => {
                let mut ops = vec![];
                for entity in self.roots(id) {
                    let mut data = self.object(entity)?.clone();
                    if data.components.parent != parent && parent != Some(entity) {
                        data.components.parent = parent;
                        ops.push(SceneOp::Replace { entity, data });
                    }
                }
                if !ops.is_empty() {
                    self.history.commit(&mut self.project, self.selected, ops)?;
                }
            }
            Action::Group(id) => self.group_below_new_parent(id)?,
            Action::Ungroup(id) => self.ungroup(id)?,
            Action::Hide(id, hidden) => self.mark_family(id, |c| c.hidden = hidden)?,
            Action::Lock(id, locked) => self.mark_family(id, |c| c.locked = locked)?,
            Action::Copy(id) | Action::Duplicate(id) => {
                self.clipboard = self
                    .family(id)
                    .into_iter()
                    .filter_map(|key| Some((key, self.project.entities().get(&key)?.clone())))
                    .collect();
                if matches!(action, Action::Duplicate(_)) {
                    self.action(Action::Paste)?;
                }
            }
            Action::Paste if self.clipboard.is_empty() => {}
            Action::Paste => {
                if self.clipboard.iter().any(|(_,d)|matches!(d.shape,Shape::Mesh(key) if !self.project.resources().contains_key(&key)&& !self.studio.models.contains_key(&key)&& !self.files.view.missing.contains(&key)&& !self.room.expects(key))){
                    return Err(SceneError::MissingResource.into());
                }
                self.paste()?;
            }
            Action::Import(chat, id) => {
                self.begin_import(None, if chat { Target::Chat } else { Target::Files }, id)
            }
            Action::CancelImport => self.cancel_import(),
            Action::Attach(id) => self.files.view.attachment = id,
            Action::Resource(id, r) => self.commit(SceneOp::Resource { id, value: Some(r) })?,
            Action::Unlink(id) => {
                let name = self.project.resources().get(&id).map(|r| r.name.clone());
                self.commit(SceneOp::Resource { id, value: None })?;
                self.message =
                    name.map(|name| Notice::info(format!("Removed {name} from the project.")));
            }
            Action::Place(id) => {
                let point = match self.menu_point.take() {
                    Some(point) => point.to_array(),
                    None => self.open_spot(id),
                };
                self.use_resource(id, Target::Scene(point, self.selected));
            }
            Action::Local(intent) => self.local_intent(&intent),
            Action::Undo | Action::Redo => {
                self.files.view.extra.clear();
                let available = self.history.available();
                self.history.step(
                    &mut self.project,
                    &mut self.selected,
                    action == Action::Redo,
                )?;
                if available[usize::from(action == Action::Redo)] {
                    let text = if action == Action::Redo {
                        "Edit restored."
                    } else {
                        "Edit undone."
                    };
                    // An older "Undo is available" would contradict this.
                    self.studio.view.message.clear();
                    if !self.studio.view.chat.is_empty() {
                        self.studio.record_tool("History", text, vec![]);
                    }
                    self.studio.view.account_feedback = false;
                    self.studio.view.error = false;
                    self.message = Some(Notice::info(text));
                }
            }
            Action::AddPickup => {
                use rengine_core::Gameplay;
                if !self
                    .project
                    .entities()
                    .values()
                    .any(|d| d.gameplay == Some(Gameplay::Player))
                {
                    return Ok(());
                }
                let turkish = self.turkish();
                let mut coins = (0..30).map(|n| crate::game::coin(n, None, turkish));
                let coin = if let Some(point) = self.menu_point.take() {
                    coins.next().map(|mut coin| {
                        coin.transform.translation[0] = point.x;
                        coin.transform.translation[1] += point.y;
                        coin.transform.translation[2] = point.z;
                        coin
                    })
                } else {
                    coins.find(|coin| self.vacant(coin.transform.translation.into(), 0.3))
                };
                let Some(mut data) = coin else {
                    self.message = Some(Notice::error(
                        "All coin positions on this course are taken.",
                    ));
                    return Ok(());
                };
                data.name = self.free_name(crate::game::coin(0, None, turkish).name.as_str());
                self.insert(data)?;
            }
            Action::Pickup(entity, points) => self.commit(SceneOp::SetPickup { entity, points })?,
            Action::Spawn(shape) => {
                let data = self.primitive(shape);
                self.insert(data)?;
            }
            Action::Delete(entity) => {
                let family = self.family(entity);
                let count = family.len();
                let name = self.project.entities().get(&entity).map(|d| {
                    let leaf = d.name.rsplit(" / ").next().unwrap_or_default();
                    leaf.to_owned()
                });
                let ops = family
                    .into_iter()
                    .map(|entity| SceneOp::DeleteEntity { entity })
                    .collect();
                self.history.commit(&mut self.project, self.selected, ops)?;
                self.message = name.map(|name| {
                    Notice::info(match count {
                        1 => format!("Deleted {name}. Undo brings it back."),
                        _ => format!("Deleted {count} objects. Undo brings them back."),
                    })
                });
                self.files.view.extra.clear();
                if self
                    .selected
                    .is_some_and(|id| !self.project.entities().contains_key(&id))
                {
                    self.selected = None;
                }
            }
            Action::Transform(entity, transform) => self.move_family(entity, transform)?,
            Action::Color(entity, color) => {
                let ops = self
                    .chosen(entity)
                    .into_iter()
                    .map(|entity| SceneOp::SetMaterial { entity, color })
                    .collect();
                self.history.commit(&mut self.project, self.selected, ops)?;
            }
        }
        Ok(())
    }

    fn object(&self, id: EntityUid) -> Result<&SceneEntity, SceneError> {
        let object = self.project.entities().get(&id);
        object.ok_or(SceneError::MissingEntity)
    }

    /// Commit one new object and select it.
    fn insert(&mut self, data: SceneEntity) -> Result<(), SceneError> {
        let entity = EntityUid::generate();
        self.commit(SceneOp::SpawnEntity { entity, data })?;
        self.files.view.extra.clear();
        self.selected = Some(entity);
        Ok(())
    }

    /// Continue the number of a taken name: "Cube 01", "Cube 02".
    pub(super) fn free_name(&self, wanted: &str) -> String {
        next_name(wanted, |name| {
            self.project.entities().values().any(|d| d.name == name)
        })
    }

    /// No other object is centered here.
    fn vacant(&self, point: Vec3, reach: f32) -> bool {
        self.project.entities().values().all(|d| {
            (Vec3::from(d.transform.translation) - point)
                .abs()
                .max_element()
                >= reach
        })
    }

    fn primitive(&mut self, shape: Shape) -> SceneEntity {
        let lift = if shape == Shape::Plane { 0.02 } else { 0.4 };
        let place = self.menu_point.take().unwrap_or_else(|| {
            let camp = self
                .flames
                .iter()
                .any(|id| self.project.entities().contains_key(id));
            let ground = if camp { starter::GROUND } else { 0. };
            // Rows in front of the origin, where the first camera looks.
            let slot = |n: u16| {
                let (column, row) = (f32::from(n % 5), f32::from(n / 5));
                Vec3::new(column * 0.86 - 1.72, ground, row * 0.86 + 2.24)
            };
            (0..500)
                .map(slot)
                .find(|p| self.vacant(*p + Vec3::Y * lift, 0.4))
                .unwrap_or_else(|| slot(0))
        });
        let name = match (shape, self.turkish()) {
            (Shape::Cube, false) => "Objects / Cube 01",
            (Shape::Cube, true) => "Nesneler / Küp 01",
            (Shape::Plane, false) => "Objects / Plane 01",
            (Shape::Plane, true) => "Nesneler / Düzlem 01",
            (Shape::Sphere, false) => "Objects / Sphere 01",
            (Shape::Sphere, true) => "Nesneler / Küre 01",
            (Shape::Cylinder, false) => "Objects / Cylinder 01",
            (Shape::Cylinder, true) => "Nesneler / Silindir 01",
            (Shape::Cone, false) => "Objects / Cone 01",
            (Shape::Cone, true) => "Nesneler / Koni 01",
            (Shape::Mesh(_), false) => "Objects / Model 01",
            (Shape::Mesh(_), true) => "Nesneler / Model 01",
        };
        SceneEntity {
            components: Default::default(),
            gameplay: None,
            name: self.free_name(name),
            shape,
            transform: Transform {
                translation: (place + Vec3::Y * lift).to_array(),
                rotation: [0., 0., 0., 1.],
                scale: [0.8; 3],
            },
            color: [0.33, 0.72, 0.94],
        }
    }

    fn host_object(&mut self, host: Host) -> SceneEntity {
        let mut data = SceneEntity {
            components: Default::default(),
            gameplay: None,
            name: self.free_name(host.label(self.turkish())),
            shape: Shape::Cube,
            transform: Transform {
                translation: [0.; 3],
                rotation: [0., 0., 0., 1.],
                scale: [1.; 3],
            },
            color: [0.3, 0.8, 1.],
        };
        let c = &mut data.components;
        let mut place = Vec3::new(0., 0.5, 0.);
        match host {
            Host::Player => {
                data.gameplay = Some(rengine_core::Gameplay::Player);
                data.shape = Shape::Sphere;
            }
            Host::Camera => {
                c.camera = true;
                place = Vec3::new(0., 2., 6.);
            }
            Host::Light => {
                c.light = true;
                data.shape = Shape::Sphere;
                data.color = [1., 0.85, 0.25];
                place = Vec3::Y * 4.;
            }
            Host::Hud => c.hud = true,
            Host::Empty => c.empty = true,
        }
        let place = match self.menu_point.take() {
            Some(point) => point + Vec3::Y * place.y,
            None => (0..100_u8)
                .map(|n| place + Vec3::X * f32::from(n))
                .find(|p| self.vacant(*p, 0.4))
                .unwrap_or(place),
        };
        data.transform.translation = place.to_array();
        data
    }

    fn group_below_new_parent(&mut self, id: EntityUid) -> Result<(), SceneError> {
        let ids = self.roots(id);
        let (mut low, mut high) = (Vec3::INFINITY, Vec3::NEG_INFINITY);
        let mut shared = None;
        for (i, id) in ids.iter().enumerate() {
            let data = self.object(*id)?;
            let center = Vec3::from(data.transform.translation);
            low = low.min(center - half_size(&data.transform));
            high = high.max(center + half_size(&data.transform));
            // The new parent stays inside a parent that all objects already have.
            let parent = data.components.parent;
            shared = if i == 0 || shared == parent {
                parent
            } else {
                None
            };
        }
        let mut data = self.host_object(Host::Empty);
        data.name = self.free_name(if self.turkish() { "Grup" } else { "Group" });
        data.components.parent = shared;
        data.transform.translation = ((low + high) * 0.5).to_array();
        let group = EntityUid::generate();
        let mut ops = vec![SceneOp::SpawnEntity {
            entity: group,
            data,
        }];
        for entity in ids {
            let mut data = self.object(entity)?.clone();
            data.components.parent = Some(group);
            ops.push(SceneOp::Replace { entity, data });
        }
        self.history.commit(&mut self.project, self.selected, ops)?;
        self.files.view.extra.clear();
        self.selected = Some(group);
        Ok(())
    }

    /// Members move up to the parent of the group and stay selected.
    fn ungroup(&mut self, group: EntityUid) -> Result<(), SceneError> {
        let data = self.object(group)?;
        let above = data.components.parent;
        let members: Vec<_> = self
            .project
            .entities()
            .iter()
            .filter(|(_, d)| d.components.parent == Some(group))
            .map(|(id, d)| (*id, d.clone()))
            .collect();
        if !data.components.empty || members.is_empty() {
            return Ok(());
        }
        let mut ids: BTreeSet<_> = members.iter().map(|(id, _)| *id).collect();
        let mut ops: Vec<_> = members
            .into_iter()
            .map(|(entity, mut data)| {
                data.components.parent = above;
                SceneOp::Replace { entity, data }
            })
            .collect();
        ops.push(SceneOp::DeleteEntity { entity: group });
        self.history.commit(&mut self.project, self.selected, ops)?;
        self.selected = ids.pop_first();
        self.files.view.extra = ids;
        Ok(())
    }

    /// Change the selection together with everything below it in one step.
    fn mark_family(
        &mut self,
        id: EntityUid,
        change: impl Fn(&mut Components),
    ) -> Result<(), SceneError> {
        let mut ops = vec![];
        for entity in self.family(id) {
            let old = self.object(entity)?;
            let mut data = old.clone();
            change(&mut data.components);
            if data != *old {
                ops.push(SceneOp::Replace { entity, data });
            }
        }
        if ops.is_empty() {
            return Ok(());
        }
        self.history.commit(&mut self.project, self.selected, ops)
    }

    fn paste(&mut self) -> Result<(), SceneError> {
        let ids: BTreeMap<_, _> = self
            .clipboard
            .iter()
            .map(|(id, _)| (*id, EntityUid::generate()))
            .collect();
        let Some((_, first)) = self.clipboard.first() else {
            return Ok(());
        };
        let shift = match self.menu_point.take() {
            Some(point) => {
                let bottom = Vec3::from(first.transform.translation)
                    - Vec3::Y * half_size(&first.transform).y;
                point - bottom
            }
            None => Vec3::X * 0.5,
        };
        let mut names: BTreeSet<String> = self
            .project
            .entities()
            .values()
            .map(|d| d.name.clone())
            .collect();
        let mut copies = vec![];
        let mut ops = vec![];
        for (id, original) in &self.clipboard {
            let mut data = original.clone();
            let inside = data.components.parent.and_then(|p| ids.get(&p).copied());
            if inside.is_none() {
                copies.push(ids[id]);
            }
            data.components.parent = inside.or(data
                .components
                .parent
                .filter(|p| self.project.entities().contains_key(p)));
            let place = Vec3::from(data.transform.translation) + shift;
            data.transform.translation = place.to_array();
            data.name = next_name(&data.name, |name| names.contains(name));
            names.insert(data.name.clone());
            ops.push(SceneOp::SpawnEntity {
                entity: ids[id],
                data,
            });
        }
        self.history.commit(&mut self.project, self.selected, ops)?;
        let mut copies = copies.into_iter();
        self.selected = copies.next();
        self.files.view.extra = copies.collect();
        Ok(())
    }

    /// The clicked object, or the whole selection it belongs to.
    fn chosen(&self, id: EntityUid) -> Vec<EntityUid> {
        let mut ids = vec![id];
        if self.selected == Some(id) {
            ids.extend(&self.files.view.extra);
        }
        ids
    }

    /// Chosen objects that do not already follow another chosen object.
    fn roots(&self, id: EntityUid) -> Vec<EntityUid> {
        let mut ids = self.chosen(id);
        let all: BTreeSet<_> = ids.iter().copied().collect();
        let parent = |id: EntityUid| self.project.entities().get(&id)?.components.parent;
        ids.retain(|id| {
            !std::iter::successors(parent(*id), |p| parent(*p)).any(|p| all.contains(&p))
        });
        ids
    }

    /// Chosen objects with everything below them.
    fn family(&self, id: EntityUid) -> Vec<EntityUid> {
        let mut ids = self.chosen(id);
        let mut seen: BTreeSet<_> = ids.iter().copied().collect();
        loop {
            let before = ids.len();
            for (&key, d) in self.project.entities() {
                if d.components.parent.is_some_and(|p| seen.contains(&p)) && seen.insert(key) {
                    ids.push(key);
                }
            }
            if before == ids.len() {
                return ids;
            }
        }
    }
    fn move_family(&mut self, entity: EntityUid, transform: Transform) -> Result<(), SceneError> {
        let ops = self.moved_family(entity, transform)?;
        let ops = ops
            .into_iter()
            .map(|(entity, transform)| SceneOp::UpdateTransform { entity, transform })
            .collect();
        self.history.commit(&mut self.project, self.selected, ops)
    }

    /// Children and other selected objects keep their place relative to the edited one.
    fn moved_family(
        &self,
        entity: EntityUid,
        transform: Transform,
    ) -> Result<Vec<(EntityUid, Transform)>, SceneError> {
        let from = self.object(entity)?.transform;
        let delta = glam::Quat::from_array(transform.rotation)
            * glam::Quat::from_array(from.rotation).inverse();
        let ratio = Vec3::from(transform.scale) / Vec3::from(from.scale);
        let mut poses = vec![];
        for key in self.family(entity) {
            let mut t = self.object(key)?.transform;
            if key == entity {
                t = transform;
            } else {
                t.translation = (Vec3::from(transform.translation)
                    + delta * ((Vec3::from(t.translation) - Vec3::from(from.translation)) * ratio))
                    .to_array();
                t.rotation = (delta * glam::Quat::from_array(t.rotation)).to_array();
                t.scale = (Vec3::from(t.scale) * ratio).to_array();
            }
            poses.push((key, t));
        }
        Ok(poses)
    }
    pub(super) fn player_spawn(
        &self,
        entity: EntityUid,
        mesh: EntityUid,
        t: Transform,
    ) -> Option<[f32; 3]> {
        Player::bind(&self.project, entity, mesh, t)
            .spawn()
            .map(|p| p.to_array())
    }

    fn player(&self) -> Option<&Player> {
        self.play.as_ref()?.game.player()
    }

    pub(super) fn round(&self) -> Option<&Round> {
        self.play.as_ref()?.game.round()
    }
    pub(super) fn player_pose(&self) -> Option<(EntityUid, rengine_assets::Locomotion)> {
        self.player().map(|p| (p.mesh, p.animation))
    }

    pub(super) fn live_transform(&self, id: EntityUid) -> Option<Transform> {
        self.play.as_ref()?.game.transform(id)
    }

    /// Objects of the running scene that have a visible shape.
    fn live(&self) -> impl Iterator<Item = (EntityUid, &SceneEntity, Transform)> {
        let objects = self.play.iter().flat_map(|play| play.game.objects());
        objects.filter_map(|(id, transform)| {
            let data = self.project.entities().get(&id)?;
            let c = &data.components;
            (!c.hidden && !c.marker()).then_some((id, data, transform))
        })
    }

    pub(super) fn play_pick(&self, rect: egui::Rect, pos: egui::Pos2) -> Option<EntityUid> {
        let shapes = self.live().map(|(id, data, t)| (id, data.shape, t));
        self.camera.pick_live(rect, pos, shapes)
    }
    pub(super) fn navigate_to(&mut self, point: Vec3) {
        if let Some(play) = &mut self.play {
            play.game.navigate_to(point);
        }
    }
    pub(super) fn player_input(&mut self, run: bool, jump: bool) {
        if let Some(play) = &mut self.play {
            play.game.buttons(run, jump);
        }
    }

    pub(super) fn advance(&mut self, dt: Duration, direction: Vec3) -> Result<(), EditorError> {
        if let Some(play) = &mut self.play {
            play.game.advance(dt, direction, &self.camera.view)?;
            play.elapsed += dt.min(rengine_ecs::MAX_FRAME_DELTA);
            if self.selected.is_some_and(|id| play.game.collected(id)) {
                self.selected = None;
                self.files.view.extra.clear();
            }
            if !self.camera.fly {
                play.game.follow(&mut self.camera.view);
            }
        }
        Ok(())
    }

    /// Everything in motion: the own selection, and objects that others move.
    fn poses(&self, preview: Option<(EntityUid, Transform)>) -> BTreeMap<EntityUid, Transform> {
        let mut poses = self.room.poses(&self.project);
        poses.extend(self.own_poses(preview));
        poses
    }

    /// The whole selection in motion, exactly as the edit will be applied.
    pub(super) fn own_poses(
        &self,
        preview: Option<(EntityUid, Transform)>,
    ) -> BTreeMap<EntityUid, Transform> {
        preview
            .and_then(|(id, transform)| self.moved_family(id, transform).ok())
            .into_iter()
            .flatten()
            .collect()
    }

    fn marked(&self, id: EntityUid) -> bool {
        self.visible_selection() == Some(id) || self.files.view.extra.contains(&id)
    }

    /// Outline an object for its own selection, or for a selected parent without a shape.
    fn highlighted(&self, id: EntityUid) -> bool {
        self.marked(id)
            || self.parents(id).any(|parent| {
                self.marked(parent)
                    && self
                        .visible_scene()
                        .entities()
                        .get(&parent)
                        .is_some_and(|d| d.components.marker())
            })
    }

    fn parents(&self, id: EntityUid) -> impl Iterator<Item = EntityUid> + '_ {
        let above = |id: EntityUid| self.visible_scene().entities().get(&id)?.components.parent;
        std::iter::successors(above(id), move |id| above(*id))
    }

    /// Symbols of objects without a shape, at the poses of this frame.
    pub(super) fn draw_markers(
        &self,
        painter: &egui::Painter,
        rect: egui::Rect,
        preview: Option<(EntityUid, Transform)>,
    ) {
        let poses = self.poses(preview);
        self.camera
            .draw_markers(painter, rect, self.visible_scene(), &poses, |id| {
                self.marked(id)
            });
    }

    /// What to show in full. A group is as large as its members.
    fn framed(&self, id: EntityUid) -> Option<Transform> {
        let scene = self.visible_scene();
        let pose = |id| {
            self.live_transform(id)
                .or_else(|| scene.entities().get(&id).map(|d| d.transform))
        };
        let own = pose(id)?;
        let (mut low, mut high) = (Vec3::INFINITY, Vec3::NEG_INFINITY);
        if scene.entities().get(&id)?.components.marker() {
            for (&key, data) in scene.entities() {
                if !data.components.marker()
                    && self.parents(key).any(|parent| parent == id)
                    && let Some(t) = pose(key)
                {
                    let center = Vec3::from(t.translation);
                    low = low.min(center - half_size(&t));
                    high = high.max(center + half_size(&t));
                }
            }
        }
        if low.x > high.x {
            return Some(own);
        }
        Some(Transform {
            translation: ((low + high) * 0.5).to_array(),
            rotation: [0., 0., 0., 1.],
            scale: (high - low).to_array(),
        })
    }

    pub(super) fn extract(&self, preview: Option<(EntityUid, Transform)>, out: &mut Vec<Instance>) {
        out.clear();
        if self.play.is_some() {
            out.extend(self.live().map(|(id, data, transform)| Instance {
                transform,
                ..instance(
                    data,
                    self.selected == Some(id) || self.files.view.extra.contains(&id),
                )
            }));
        } else {
            let poses = self.poses(preview);
            for (&id, data) in self.visible_scene().entities() {
                if data.components.hidden || data.components.marker() {
                    continue;
                }
                let mut draw = instance(data, self.highlighted(id));
                if let Some(transform) = poses.get(&id) {
                    draw.transform = *transform;
                }
                out.push(draw);
            }
            out.extend(self.ghosts().iter().map(|data| instance(data, false)));
        }
        let missing = |id| {
            let mut known = self.files.view.missing.iter();
            known.any(|key| rengine_game::source(&self.project, *key) == id)
        };
        for draw in out {
            if let Shape::Mesh(id) = draw.shape {
                draw.shape = Shape::Mesh(rengine_game::source(self.visible_scene(), id));
            }
            if let Some(t) = draw.texture {
                draw.texture = self.visible_scene().resources().get(&t).map(|r| r.source);
            }
            if let Shape::Mesh(id) = draw.shape
                && !self.studio.models.contains_key(&id)
            {
                draw.shape = Shape::Cube;
                draw.color = if self.room.expects(id) && !missing(id) {
                    [0.42, 0.52, 0.7]
                } else {
                    [1., 0.18, 0.35]
                };
            }
        }
    }
}

#[cfg(test)]
mod tests;
