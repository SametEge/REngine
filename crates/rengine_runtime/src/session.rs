use std::time::Duration;

use bevy_ecs::prelude::{Component, Entity, Query, ResMut, Resource};
use glam::Vec3;
use rengine_ai::ProposalReceiver;
use rengine_audio::ClipPool;
use rengine_collab::CollabTransport;
use rengine_core::{
    EntityUid, OpBatch, ProjectSnapshot, SceneEntity, SceneError, SceneOp, Shape, Transform,
};
use rengine_ecs::{Simulation, World};
use rengine_physics::PhysicsWorld;
use rengine_render::Instance;
use rengine_ui::Action;
use uuid::Uuid;

use crate::{EditorError, FIXED_HZ, interaction::Camera, starter};

#[derive(Component)]
struct Primitive {
    id: EntityUid,
    instance: Instance,
    flame: Option<(f32, f32, f32)>,
}

#[derive(Resource)]
struct Controls {
    direction: Vec3,
    controlled: Option<EntityUid>,
    time: f32,
}

fn fixed_update(mut controls: ResMut<Controls>, mut objects: Query<&mut Primitive>) {
    const STEP: f32 = 1.0 / FIXED_HZ as f32;
    controls.time += STEP;
    for mut object in &mut objects {
        if Some(object.id) == controls.controlled {
            let p = Vec3::from(object.instance.transform.translation);
            object.instance.transform.translation = (p + controls.direction * (STEP * 2.4))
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
    /// Optional outstanding AI result.
    pub proposal: Option<ProposalReceiver>,
    pub(super) selected: Option<EntityUid>,
    pub(super) camera: Camera,
    pub(super) grid: bool,
    pub(super) message: Option<String>,
    flames: Vec<EntityUid>,
    next_primitive: u64,
}

fn instance(data: &SceneEntity, selected: bool) -> Instance {
    Instance {
        shape: data.shape,
        transform: data.transform,
        color: data.color,
        selected,
    }
}

impl EditorSession {
    /// Open a new in-memory copy of Pine Ridge.
    pub fn starter() -> Result<Self, SceneError> {
        let initial = starter::build()?;
        Ok(Self {
            project: initial.project,
            play: None,
            room: None,
            proposal: None,
            selected: Some(initial.selected),
            camera: Camera::default(),
            grid: true,
            message: None,
            flames: initial.flames,
            next_primitive: 1,
        })
    }

    fn commit(&mut self, op: SceneOp) -> Result<(), SceneError> {
        self.project.apply(&OpBatch {
            batch_id: Uuid::new_v4(),
            base_revision: self.project.revision(),
            ops: vec![op],
        })
    }

    fn toggle_play(&mut self) -> Result<(), EditorError> {
        if let Some(play) = self.play.take() {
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
                        instance: instance(data, false),
                        flame,
                    })
                    .id(),
            );
        }
        world.insert_resource(Controls {
            direction: Vec3::ZERO,
            controlled: self.selected,
            time: 0.0,
        });
        self.play = Some(PlaySession {
            simulation: Simulation::new(world, |schedule| schedule.add_system(fixed_update))?,
            objects,
            physics: PhysicsWorld::default(),
            clips: ClipPool::new()?,
            restore_camera: self.camera.clone(),
        });
        Ok(())
    }

    pub(super) fn action(&mut self, action: Action) -> Result<(), EditorError> {
        self.message = None;
        match action {
            Action::TogglePlay => self.toggle_play()?,
            Action::ToggleGrid => self.grid = !self.grid,
            Action::ResetCamera => self.camera = Camera::default(),
            Action::Focus(id) => {
                if let Some(data) = self.project.entities().get(&id) {
                    self.camera.focus(&data.transform);
                }
            }
            _ if self.play.is_some() => return Ok(()),
            Action::Select(selection) => {
                self.selected = selection.filter(|id| self.project.entities().contains_key(id))
            }
            Action::Spawn(shape) => {
                let id = EntityUid::generate();
                let n = self.next_primitive;
                let x = ((n - 1) % 5) as f32 * 0.86 - 1.72;
                let y = starter::GROUND + if shape == Shape::Plane { 0.02 } else { 0.4 };
                let data = SceneEntity {
                    name: format!("Objects / {shape:?} {n:02}"),
                    shape,
                    transform: Transform {
                        translation: [x, y, 2.24],
                        rotation: [0., 0., 0., 1.],
                        scale: [0.8; 3],
                    },
                    color: [0.33, 0.72, 0.94],
                };
                self.commit(SceneOp::SpawnEntity { entity: id, data })?;
                self.selected = Some(id);
                self.next_primitive = self.next_primitive.saturating_add(1);
            }
            Action::Delete(entity) => {
                self.commit(SceneOp::DeleteEntity { entity })?;
                if self.selected == Some(entity) {
                    self.selected = None;
                }
            }
            Action::Transform(entity, transform) => {
                self.commit(SceneOp::UpdateTransform { entity, transform })?
            }
            Action::Color(entity, color) => self.commit(SceneOp::SetMaterial { entity, color })?,
        }
        Ok(())
    }

    pub(super) fn advance(&mut self, dt: Duration, direction: Vec3) -> Result<(), EditorError> {
        if let Some(play) = &mut self.play {
            // Keep a short key tap until at least one fixed update consumes it.
            if direction != Vec3::ZERO {
                play.simulation
                    .world_mut()
                    .get_resource_mut::<Controls>()
                    .ok_or(EditorError::MissingInput)?
                    .direction = direction.normalize_or_zero();
            }
            if play.simulation.advance(dt)? > 0 {
                play.simulation
                    .world_mut()
                    .get_resource_mut::<Controls>()
                    .ok_or(EditorError::MissingInput)?
                    .direction = Vec3::ZERO;
            }
        }
        Ok(())
    }

    pub(super) fn extract(&self, preview: Option<(EntityUid, Transform)>, out: &mut Vec<Instance>) {
        out.clear();
        if let Some(play) = &self.play {
            for &entity in &play.objects {
                if let Some(item) = play.simulation.world().get::<Primitive>(entity) {
                    out.push(item.instance);
                }
            }
        } else {
            for (&id, data) in self.project.entities() {
                let mut draw = instance(data, self.selected == Some(id));
                if let Some((_, transform)) = preview.filter(|(target, _)| *target == id) {
                    draw.transform = transform;
                }
                out.push(draw);
            }
        }
    }
}

#[cfg(test)]
mod tests;
