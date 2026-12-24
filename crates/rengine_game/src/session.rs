//! One disposable run of a scene. The authored project is read once and never changed.

use std::time::Duration;

use bevy_ecs::prelude::{Component, Entity, Query, ResMut, Resource};
use glam::{Mat3, Quat, Vec3};
use rengine_core::{EntityUid, Gameplay, ProjectSnapshot, Shape, Transform};
use rengine_ecs::{FIXED_HZ, Simulation, SimulationError, World};

use crate::{
    Player, View,
    course::{Round, WALK},
};

/// Length of one tick in seconds.
pub(crate) const STEP: f32 = 1.0 / FIXED_HZ as f32;

#[derive(Component)]
struct Body {
    id: EntityUid,
    role: Option<Gameplay>,
    collected: bool,
    transform: Transform,
    /// Lower end, height and phase of a flame.
    flame: Option<(f32, f32, f32)>,
}

#[derive(Resource)]
struct Controls {
    obstacles: Vec<Obstacle>,
    direction: Vec3,
    /// Object that the keys move: the character, or the preferred object of a plain scene.
    controlled: Option<EntityUid>,
    time: f32,
    player: Option<Player>,
    round: Option<Round>,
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

fn fixed_update(mut controls: ResMut<Controls>, mut objects: Query<&mut Body>) {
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
                object.transform.translation = round.position.to_array();
            } else if !object.collected
                && let Some(role) = object.role
            {
                object.collected = round.contact(role, &object.transform);
            }
        }
        return;
    }
    for mut object in &mut objects {
        if Some(object.id) == controls.controlled {
            if let Some(player) = &mut controls.player {
                player.step(STEP, direction, run, jump, &mut object.transform);
                continue;
            }
            let p = Vec3::from(object.transform.translation);
            object.transform.translation = play_motion(
                &controls.obstacles,
                object.id,
                Vec3::from(object.transform.scale) * 0.5,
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
            object.transform.scale[1] = h;
            object.transform.translation[1] = (base + 0.5 * h).clamp(-100_000., 100_000.);
        }
    }
}

/// Half of the axis-aligned box around an object.
pub fn half_size(t: &Transform) -> Vec3 {
    Mat3::from_quat(Quat::from_array(t.rotation)).abs() * Vec3::from(t.scale) * 0.5
}

/// Stored file behind a mesh or texture reference. Generated models are their own source.
pub fn source(scene: &ProjectSnapshot, id: EntityUid) -> EntityUid {
    scene.resources().get(&id).map_or(id, |r| r.source)
}

/// Clips that start together with the scene.
pub fn sounds(scene: &ProjectSnapshot) -> impl Iterator<Item = &rengine_core::Resource> {
    scene
        .entities()
        .values()
        .filter(|d| !d.components.hidden)
        .filter_map(|d| scene.resources().get(&d.components.sound?))
}

/// A running scene.
pub struct Game {
    simulation: Simulation,
    objects: Vec<Entity>,
    /// Pose of a visible camera object. It replaces the view that follows the player.
    camera: Option<Transform>,
}

impl Game {
    /// Start a scene. `playable` tells whether a mesh is an animated character. Between
    /// several characters `preferred` is controlled, and without a player or a character the
    /// keys move that object.
    pub fn new(
        scene: &ProjectSnapshot,
        flames: &[EntityUid],
        preferred: Option<EntityUid>,
        playable: impl Fn(EntityUid) -> bool,
    ) -> Result<Self, SimulationError> {
        let mut world = World::new();
        let mut objects = Vec::with_capacity(scene.entities().len());
        for (&id, data) in scene.entities() {
            let flame = flames.iter().position(|f| *f == id).map(|index| {
                let h = data.transform.scale[1];
                (
                    data.transform.translation[1] - h * 0.5,
                    h,
                    index as f32 * 0.7,
                )
            });
            let body = Body {
                id,
                role: data.gameplay.filter(|_| !data.components.hidden),
                collected: false,
                transform: data.transform,
                flame,
            };
            objects.push(world.spawn(body).id());
        }
        let visible = || {
            scene
                .entities()
                .iter()
                .filter(|(_, d)| !d.components.hidden)
        };
        let round = Round::from_scene(scene);
        let character = visible()
            .filter_map(|(&id, data)| match data.shape {
                Shape::Mesh(mesh) if playable(mesh) => Some((id, mesh, data.transform)),
                _ => None,
            })
            .max_by_key(|(id, _, _)| Some(*id) == preferred)
            .filter(|_| round.is_none());
        let obstacles = visible()
            .filter(|(_, d)| d.components.collider)
            .map(|(&id, d)| Obstacle {
                id,
                center: d.transform.translation.into(),
                half: half_size(&d.transform),
            })
            .collect();
        let camera = visible()
            .find(|(_, d)| d.components.camera)
            .map(|(_, d)| d.transform);
        world.insert_resource(Controls {
            obstacles,
            round,
            run: false,
            jump: false,
            player: character.map(|(id, mesh, t)| Player::bind(scene, id, mesh, t)),
            direction: Vec3::ZERO,
            controlled: character.map(|(id, _, _)| id).or(preferred),
            time: 0.0,
        });
        Ok(Self {
            simulation: Simulation::new(world, |schedule| schedule.add_system(fixed_update))?,
            objects,
            camera,
        })
    }

    fn controls(&self) -> Option<&Controls> {
        self.simulation.world().get_resource::<Controls>()
    }

    fn bodies(&self) -> impl Iterator<Item = &Body> {
        self.objects
            .iter()
            .filter_map(|&key| self.simulation.world().get::<Body>(key))
    }

    /// Objects still in the scene with their current poses, ordered like the project.
    pub fn objects(&self) -> impl Iterator<Item = (EntityUid, Transform)> {
        self.bodies()
            .filter(|b| !b.collected)
            .map(|b| (b.id, b.transform))
    }

    /// Current pose of an object, unless it was collected.
    pub fn transform(&self, id: EntityUid) -> Option<Transform> {
        self.objects().find(|(key, _)| *key == id).map(|(_, t)| t)
    }

    /// The player has already picked this object up.
    pub fn collected(&self, id: EntityUid) -> bool {
        self.bodies().any(|b| b.id == id && b.collected)
    }

    /// Score and progress of a course.
    pub fn round(&self) -> Option<&Round> {
        self.controls()?.round.as_ref()
    }

    /// The controlled character of a scene without a round.
    pub fn player(&self) -> Option<&Player> {
        self.controls()?.player.as_ref()
    }

    /// First view of the scene, if the scene itself asks for one.
    pub fn start_view(&self) -> Option<View> {
        self.camera
            .map(View::from_marker)
            .or_else(|| self.round().map(|_| View::course()))
    }

    /// Keep the player in the picture. A camera object keeps its own place.
    pub fn follow(&self, view: &mut View) {
        if self.camera.is_some() {
            return;
        }
        if let Some(player) = self.player() {
            view.pivot = player.position;
        } else if let Some(round) = self.round() {
            view.pivot = round.position - Vec3::Z * 1.9;
        }
    }

    /// Walk to a clicked point on the ground.
    pub fn navigate_to(&mut self, point: Vec3) {
        if let Some(mut controls) = self.simulation.world_mut().get_resource_mut::<Controls>()
            && let Some(round) = &mut controls.round
        {
            round.target = Some(point);
        }
    }

    /// Hold the run key, and remember a jump until the next tick.
    pub fn buttons(&mut self, run: bool, jump: bool) {
        if let Some(mut controls) = self.simulation.world_mut().get_resource_mut::<Controls>() {
            controls.run = run;
            controls.jump |= jump;
        }
    }

    /// Run the ticks that are due. `direction` holds the movement keys as seen in `view`.
    pub fn advance(
        &mut self,
        elapsed: Duration,
        direction: Vec3,
        view: &View,
    ) -> Result<(), SimulationError> {
        // Keep a short key tap until at least one fixed update consumes it.
        if direction != Vec3::ZERO
            && let Some(mut controls) = self.simulation.world_mut().get_resource_mut::<Controls>()
        {
            controls.direction = if controls.player.is_some() || controls.round.is_some() {
                view.ground_direction(direction)
            } else {
                direction.normalize_or_zero()
            };
        }
        if self.simulation.advance(elapsed)? > 0
            && let Some(mut controls) = self.simulation.world_mut().get_resource_mut::<Controls>()
        {
            controls.direction = Vec3::ZERO;
        }
        Ok(())
    }

    /// Whether the rules let the round's player walk straight along one axis, with `room` to
    /// spare on every side. Only a start that is already tight may be left without it.
    pub(crate) fn passes(&self, from: Vec3, to: Vec3, room: f32) -> bool {
        let Some(controls) = self.controls() else {
            return false;
        };
        let Some(round) = &controls.round else {
            return false;
        };
        let wide = round.radius + room;
        // No spare height, because the player touches the ground that it stands on.
        let half = Vec3::new(wide, round.radius, wide);
        let count = ((to - from).length() / (WALK * STEP)).ceil().max(1.);
        let mut here = from;
        (1..=count as u32).all(|n| {
            let next = from + (to - from) * (n as f32 / count);
            let carried = |radius| round.carries(next, radius) || !round.carries(here, radius);
            let free = carried(round.radius)
                && carried(wide)
                && play_motion(&controls.obstacles, round.id, half, here, next) == next;
            here = next;
            free
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::course;
    use rengine_core::{SceneError, SceneOp};

    type Check = Result<(), Box<dyn std::error::Error>>;

    #[test]
    fn a_round_is_won_with_the_same_keys_as_in_the_editor() -> Check {
        let scene = course::build(1, false)?;
        let mut game = Game::new(&scene, &[], None, |_| false)?;
        let view = game.start_view().ok_or(SceneError::MissingEntity)?;
        assert_eq!(view, View::course());
        let total = game.objects().count();
        for _ in 0..180 {
            game.advance(Duration::from_millis(17), Vec3::NEG_Z, &view)?;
        }
        let round = game.round().ok_or(SceneError::MissingEntity)?;
        assert_eq!((round.score, round.goal, round.finished), (1, 1, true));
        assert_eq!(game.objects().count(), total - 1);
        let coin = scene
            .entities()
            .iter()
            .find(|(_, d)| matches!(d.gameplay, Some(Gameplay::Collectible { .. })))
            .map(|(id, _)| *id)
            .ok_or(SceneError::MissingEntity)?;
        assert!(game.collected(coin) && game.transform(coin).is_none());
        let mut following = view;
        game.follow(&mut following);
        assert!(following.pivot.z < -5.);
        Ok(())
    }

    #[test]
    fn a_visible_camera_object_fixes_the_view_and_a_hidden_one_does_not() -> Check {
        let mut scene = course::build(1, false)?;
        let mut data = course::coin(0, None, false);
        data.gameplay = None;
        data.components.camera = true;
        data.transform.translation = [0., 9., 9.];
        let entity = EntityUid::generate();
        scene.edit(&[SceneOp::SpawnEntity {
            entity,
            data: data.clone(),
        }])?;
        let game = Game::new(&scene, &[], None, |_| false)?;
        let mut view = game.start_view().ok_or(SceneError::MissingEntity)?;
        assert!((view.eye() - Vec3::new(0., 9., 9.)).length() < 1e-4);
        let before = view;
        game.follow(&mut view);
        assert_eq!(view, before);
        data.components.hidden = true;
        scene.edit(&[SceneOp::Replace { entity, data }])?;
        let game = Game::new(&scene, &[], None, |_| false)?;
        assert_eq!(game.start_view(), Some(View::course()));
        Ok(())
    }
}
