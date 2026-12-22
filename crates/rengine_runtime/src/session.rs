mod player;
use player::Player;
use std::{
    collections::{BTreeMap, BTreeSet},
    time::Duration,
};

use bevy_ecs::prelude::{Component, Entity, Query, ResMut, Resource};
use glam::Vec3;
use rengine_audio::ClipPool;
use rengine_collab::CollabTransport;
use rengine_core::{
    Components, EntityUid, OpBatch, ProjectSnapshot, SceneEntity, SceneError, SceneOp, Shape,
    Transform,
};
use rengine_ecs::{Simulation, World};
use rengine_physics::PhysicsWorld;
use rengine_render::Instance;
use rengine_ui::{Action, Host, Notice};

use crate::{
    EditorError, FIXED_HZ, history::History, interaction::Camera, library::Target, starter,
    studio::Studio,
};

#[derive(Component)]
struct Primitive {
    id: EntityUid,
    role: Option<rengine_core::Gameplay>,
    collected: bool,
    instance: Instance,
    flame: Option<(f32, f32, f32)>,
}

#[derive(Resource)]
struct Controls {
    obstacles: Vec<Obstacle>,
    direction: Vec3,
    controlled: Option<EntityUid>,
    time: f32,
    player: Option<Player>,
    round: Option<crate::game::Round>,
    run: bool,
    jump: bool,
}

struct Obstacle {
    id: EntityUid,
    center: Vec3,
    half: Vec3,
}
fn play_motion(blocks: &[Obstacle], id: EntityUid, half: Vec3, from: Vec3, to: Vec3) -> Vec3 {
    let mut position = from;
    for axis in [0, 2] {
        let mut trial = position;
        trial[axis] = to[axis];
        let blocked = blocks.iter().any(|b| {
            if b.id == id {
                return false;
            }
            let sum = b.half + half;
            let next = (trial - b.center).abs();
            let prev = (position - b.center).abs();
            next.cmplt(sum).all() && (prev[axis] >= sum[axis] || next[axis] < prev[axis])
        });
        if !blocked {
            position = trial;
        }
    }
    position
}
fn fixed_update(mut controls: ResMut<Controls>, mut objects: Query<&mut Primitive>) {
    const STEP: f32 = 1.0 / FIXED_HZ as f32;
    controls.time += STEP;
    let direction = controls.direction;
    let run = controls.run;
    let jump = std::mem::take(&mut controls.jump);
    let Controls {
        round, obstacles, ..
    } = &mut *controls;
    if let Some(round) = round {
        let from = round.position;
        round.step(direction, STEP, run);
        round.position = play_motion(
            obstacles,
            round.id,
            Vec3::splat(round.radius),
            from,
            round.position,
        );
        round.settle(from);
        for mut object in &mut objects {
            if object.id == round.id {
                object.instance.transform.translation = round.position.to_array();
            } else if !object.collected
                && let Some(role) = object.role
            {
                object.collected = round.contact(role, &object.instance.transform);
            }
        }
        return;
    }
    for mut object in &mut objects {
        if Some(object.id) == controls.controlled {
            if let Some(player) = &mut controls.player {
                player.step(STEP, direction, run, jump, &mut object.instance.transform);
                continue;
            }
            let p = Vec3::from(object.instance.transform.translation);
            object.instance.transform.translation = play_motion(
                &controls.obstacles,
                object.id,
                Vec3::from(object.instance.transform.scale) * 0.5,
                p,
                p + controls.direction * (STEP * 2.4),
            )
            .clamp(Vec3::splat(-100_000.), Vec3::splat(100_000.))
            .to_array();
        }
        if let Some((base, height, phase)) = object.flame {
            let t = controls.time + phase;
            let h = (height * (1.0 + 0.13 * (t * 9.0).sin() + 0.08 * (t * 17.0).cos()))
                .clamp(0.001, 1000.);
            object.instance.transform.scale[1] = h;
            object.instance.transform.translation[1] = (base + 0.5 * h).clamp(-100_000., 100_000.);
        }
    }
}

/// Disposable state for one local playtest. Authoring operations never target this world.
pub struct PlaySession {
    /// Fixed-step ECS instantiated from a committed revision.
    pub simulation: Simulation,
    /// Local physics storage reserved for simulated bodies.
    pub physics: PhysicsWorld,
    /// Local decoded clips.
    pub clips: ClipPool,
    _playback: Option<rengine_audio::Playback>,
    restore_camera: Camera,
    objects: Vec<Entity>,
}

/// The authoring project and optional local services outlive window recreation.
pub struct EditorSession {
    /// Current committed authoring model.
    pub project: ProjectSnapshot,
    /// Local Play state. Absent while editing.
    pub play: Option<PlaySession>,
    /// Optional asynchronous room adapter.
    pub room: Option<Box<dyn CollabTransport>>,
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
    /// Owner of system dialogs.
    #[cfg(windows)]
    pub(super) window: Option<std::sync::Arc<winit::window::Window>>,
    pub(super) files: crate::projects::Projects,
    pub(super) flames: Vec<EntityUid>,
    pub(super) clipboard: Vec<(EntityUid, SceneEntity)>,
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

/// Half of the axis-aligned box around an object.
fn half_size(t: &Transform) -> Vec3 {
    glam::Mat3::from_quat(glam::Quat::from_array(t.rotation)).abs() * Vec3::from(t.scale) * 0.5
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
            room: None,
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
            #[cfg(windows)]
            window: None,
            files: Default::default(),
            flames: initial.flames,
            clipboard: vec![],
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

    fn toggle_play(&mut self) -> Result<(), EditorError> {
        self.camera.fly = false;
        if let Some(play) = self.play.take() {
            self.studio.view.controlling_player = false;
            self.camera = play.restore_camera;
            return Ok(());
        }
        let mut world = World::new();
        let mut objects = Vec::with_capacity(self.project.entities().len());
        for (&id, data) in self.project.entities() {
            let flame = self.flames.iter().position(|f| *f == id).map(|index| {
                let h = data.transform.scale[1];
                (
                    data.transform.translation[1] - h * 0.5,
                    h,
                    index as f32 * 0.7,
                )
            });
            objects.push(
                world
                    .spawn(Primitive {
                        id,
                        role: data.gameplay.filter(|_| !data.components.hidden),
                        collected: false,
                        instance: instance(data, false),
                        flame,
                    })
                    .id(),
            );
        }
        let player = self
            .project
            .entities()
            .iter()
            .filter(|(_, data)| !data.components.hidden)
            .filter_map(|(&id, data)| {
                let Shape::Mesh(mesh) = data.shape else {
                    return None;
                };
                self.studio
                    .models
                    .get(&mesh)?
                    .playable()
                    .then_some((id, mesh, data.transform))
            })
            .max_by_key(|(id, _, _)| Some(*id) == self.selected);
        let round = crate::game::Round::from_scene(&self.project);
        let player = player.filter(|_| round.is_none());
        self.studio.view.controlling_player = player.is_some();
        let restore_camera = self.camera.clone();
        if round.is_some() {
            self.camera = Camera::course();
        }

        if let Some(marker) = self
            .project
            .entities()
            .values()
            .find(|d| d.components.camera && !d.components.hidden)
        {
            self.camera = Camera::from_marker(marker.transform);
        }
        let obstacles = self
            .project
            .entities()
            .iter()
            .filter(|(_, d)| d.components.collider && !d.components.hidden)
            .map(|(&id, d)| {
                let t = d.transform;
                Obstacle {
                    id,
                    center: t.translation.into(),
                    half: half_size(&t),
                }
            })
            .collect();
        world.insert_resource(Controls {
            obstacles,
            round,
            run: false,
            jump: false,
            player: player.map(|(id, mesh, t)| Player::bind(&self.project, id, mesh, t)),
            direction: Vec3::ZERO,
            controlled: player.map(|(id, _, _)| id).or(self.selected),
            time: 0.0,
        });
        let mut playback = None;
        for data in self
            .project
            .entities()
            .values()
            .filter(|d| !d.components.hidden)
        {
            if let Some(r) = data
                .components
                .sound
                .and_then(|key| self.project.resources().get(&key))
                && let Some(clip) = self.library.clips.get(&r.source)
            {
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
            simulation: Simulation::new(world, |schedule| schedule.add_system(fixed_update))?,
            objects,
            physics: PhysicsWorld::default(),
            clips: ClipPool::new()?,
            restore_camera,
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
            Action::ResetCamera => self.camera.reset(),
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
                if self.clipboard.iter().any(|(_,d)|matches!(d.shape,Shape::Mesh(key) if !self.project.resources().contains_key(&key)&& !self.studio.models.contains_key(&key)&& !self.files.view.missing.contains(&key))){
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
        self.play
            .as_ref()?
            .simulation
            .world()
            .get_resource::<Controls>()?
            .player
            .as_ref()
    }

    pub(super) fn round(&self) -> Option<&crate::game::Round> {
        self.play
            .as_ref()?
            .simulation
            .world()
            .get_resource::<Controls>()?
            .round
            .as_ref()
    }
    pub(super) fn player_pose(&self) -> Option<(EntityUid, rengine_assets::Locomotion)> {
        self.player().map(|p| (p.mesh, p.animation))
    }

    pub(super) fn live_transform(&self, id: EntityUid) -> Option<Transform> {
        let play = self.play.as_ref()?;
        play.objects.iter().find_map(|&key| {
            let obj = play.simulation.world().get::<Primitive>(key)?;
            (obj.id == id && !obj.collected).then_some(obj.instance.transform)
        })
    }

    pub(super) fn play_pick(&self, rect: egui::Rect, pos: egui::Pos2) -> Option<EntityUid> {
        let play = self.play.as_ref()?;
        self.camera.pick_live(
            rect,
            pos,
            play.objects.iter().filter_map(|&key| {
                let item = play.simulation.world().get::<Primitive>(key)?;
                let c = self.project.entities().get(&item.id)?.components;
                (!item.collected && !c.hidden && !c.marker()).then_some((
                    item.id,
                    item.instance.shape,
                    item.instance.transform,
                ))
            }),
        )
    }
    pub(super) fn navigate_to(&mut self, point: Vec3) {
        if let Some(play) = &mut self.play
            && let Some(mut controls) = play.simulation.world_mut().get_resource_mut::<Controls>()
            && let Some(game) = &mut controls.round
        {
            game.target = Some(point);
        }
    }
    pub(super) fn player_input(&mut self, run: bool, jump: bool) {
        if let Some(play) = &mut self.play
            && let Some(mut c) = play.simulation.world_mut().get_resource_mut::<Controls>()
        {
            c.run = run;
            c.jump |= jump;
        }
    }

    pub(super) fn advance(&mut self, dt: Duration, direction: Vec3) -> Result<(), EditorError> {
        if let Some(play) = &mut self.play {
            // Keep a short key tap until at least one fixed update consumes it.
            if direction != Vec3::ZERO {
                let mut controls = play
                    .simulation
                    .world_mut()
                    .get_resource_mut::<Controls>()
                    .ok_or(EditorError::MissingInput)?;
                controls.direction = if controls.player.is_some() || controls.round.is_some() {
                    self.camera.ground_direction(direction)
                } else {
                    direction.normalize_or_zero()
                };
            }
            if play.simulation.advance(dt)? > 0 {
                play.simulation
                    .world_mut()
                    .get_resource_mut::<Controls>()
                    .ok_or(EditorError::MissingInput)?
                    .direction = Vec3::ZERO;
            }
            if self.selected.is_some_and(|id| {
                play.objects.iter().any(|&key| {
                    play.simulation
                        .world()
                        .get::<Primitive>(key)
                        .is_some_and(|o| o.id == id && o.collected)
                })
            }) {
                self.selected = None;
                self.files.view.extra.clear();
            }
            if self.camera.fly
                || self
                    .project
                    .entities()
                    .values()
                    .any(|d| d.components.camera && !d.components.hidden)
            {
                return Ok(());
            }
            if let Some(player) = self.player() {
                let pos = player.position;
                self.camera.follow(pos);
            } else if let Some(game) = self.round() {
                let pos = game.position;
                self.camera.follow(pos - Vec3::Z * 1.9);
            }
        }
        Ok(())
    }

    /// The whole selection in motion, exactly as the edit will be applied.
    fn poses(&self, preview: Option<(EntityUid, Transform)>) -> BTreeMap<EntityUid, Transform> {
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
        if let Some(play) = &self.play {
            for &entity in &play.objects {
                if let Some(item) = play.simulation.world().get::<Primitive>(entity)
                    && !item.collected
                {
                    let c = self.project.entities()[&item.id].components;
                    if !c.hidden && !c.marker() {
                        out.push(Instance {
                            selected: self.selected == Some(item.id)
                                || self.files.view.extra.contains(&item.id),
                            ..item.instance
                        });
                    }
                }
            }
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
        }
        for draw in out {
            if let Shape::Mesh(id) = draw.shape
                && let Some(r) = self.visible_scene().resources().get(&id)
            {
                draw.shape = Shape::Mesh(r.source);
            }
            if let Some(t) = draw.texture {
                draw.texture = self.visible_scene().resources().get(&t).map(|r| r.source);
            }
            if let Shape::Mesh(id) = draw.shape
                && !self.studio.models.contains_key(&id)
            {
                draw.shape = Shape::Cube;
                draw.color = [1., 0.18, 0.35];
            }
        }
    }
}

#[cfg(test)]
mod tests;
