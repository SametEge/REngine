//! Kinematic upright cylinder against static scene bounds at fixed simulation ticks.
use glam::{Mat3, Quat, Vec2, Vec3};
use rengine_assets::Locomotion;
use rengine_core::{EntityUid, ProjectSnapshot, Transform};

/// Ground of the starter scene. Its edge is also the edge of the walkable world.
pub(crate) const MEADOW: &str = "Landscape / Meadow";

struct Block {
    center: Vec3,
    half: Vec3,
}

/// An imported character that walks, runs and jumps through a scene.
pub struct Player {
    /// Animated model of the character.
    pub mesh: EntityUid,
    /// Current pose for the renderer.
    pub animation: Locomotion,
    /// Center of the character.
    pub position: Vec3,
    floor: f32,
    height: f32,
    radius: f32,
    speed: f32,
    vertical: f32,
    blocks: Vec<Block>,
    grounded: bool,
    boundary: Option<(Vec2, Vec2)>,
}

impl Player {
    /// Prepare the obstacles around a character at `transform`.
    pub fn bind(
        scene: &ProjectSnapshot,
        entity: EntityUid,
        mesh: EntityUid,
        transform: Transform,
    ) -> Self {
        let height = transform.scale[1];
        let position = Vec3::from(transform.translation);
        let floor = position.y - height * 0.5;
        let boundary = scene
            .entities()
            .values()
            .find(|data| {
                data.name == MEADOW && data.shape == rengine_core::Shape::Cylinder
            })
            .and_then(|data| {
                let [x, _, z] = data.transform.translation;
                let [w, _, d] = data.transform.scale;
                let center = Vec2::new(x, z);
                let radii = Vec2::new(w, d) * 0.49 - Vec2::splat(height * 0.15);
                (radii.min_element() > 0.
                    && ((Vec2::new(position.x, position.z) - center) / radii).length_squared()
                        <= 1.)
                    .then_some((center, radii))
            });
        let blocks = scene
            .entities()
            .iter()
            .filter_map(|(&id, d)| {
                if id == entity
                    || d.components.hidden
                    || d.components.marker()
                    || (!d.components.collider && (boundary.is_none() || d.components.walkable))
                {
                    return None;
                }
                let t = d.transform;
                let center = Vec3::from(t.translation);
                let half =
                    Mat3::from_quat(Quat::from_array(t.rotation)).abs() * Vec3::from(t.scale) * 0.5;
                // Ground and shallow details such as trail stones are walkable.
                (center.y + half.y > floor + 0.09).then_some(Block { center, half })
            })
            .collect();
        Self {
            mesh,
            animation: Locomotion::default(),
            position,
            floor,
            height,
            radius: height * 0.15,
            speed: 0.,
            vertical: 0.,
            blocks,
            grounded: true,
            boundary,
        }
    }

    fn outside(&self, p: Vec3) -> bool {
        self.boundary.is_some_and(|(center, radii)| {
            ((Vec2::new(p.x, p.z) - center) / radii).length_squared() > 1.
        })
    }

    fn overlaps(&self, b: &Block, p: Vec3) -> bool {
        let gap = (p - b.center).abs() - b.half;
        let separation = Vec2::new(gap.x, gap.z).max(Vec2::ZERO);
        separation.length_squared() < self.radius * self.radius
    }

    fn collides(&self, p: Vec3) -> bool {
        self.outside(p)
            || self.blocks.iter().any(|b| {
                let gap = (p - b.center).abs() - b.half;
                gap.y < self.height * 0.5 - 0.0001 && self.overlaps(b, p)
            })
    }

    /// Free ground at the start, or close to it.
    pub fn spawn(&self) -> Option<Vec3> {
        // Keep the first spawn close to the trail, then search nearby free ground.
        let offset = self.radius * 2. + 0.2;
        (0..=6)
            .flat_map(|ring| {
                (0..(ring * 8).max(1)).map(move |i| {
                    let angle = std::f32::consts::TAU * i as f32 / (ring * 8).max(1) as f32;
                    self.position + Vec3::new(angle.cos(), 0., angle.sin()) * offset * ring as f32
                })
            })
            .find(|p| !self.collides(*p))
    }

    /// Move for one tick and write the new pose to `t`.
    pub fn step(&mut self, dt: f32, direction: Vec3, run: bool, jump: bool, t: &mut Transform) {
        let rest = (self.floor + self.height * 0.5).min(100_000.);
        if jump && self.grounded {
            self.vertical = 4.6
        }
        self.vertical -= 12. * dt;
        let mut y = (self.position.y + self.vertical * dt).clamp(rest, 100_000.);
        self.grounded = y <= rest;
        for block in &self.blocks {
            if !self.overlaps(block, self.position) {
                continue;
            }
            let top = block.center.y + block.half.y + self.height * 0.5;
            let bottom = block.center.y - block.half.y - self.height * 0.5;
            if self.position.y >= top - 0.0001 && y <= top {
                y = top;
                self.grounded = true;
            } else if self.position.y <= bottom + 0.0001 && y >= bottom {
                y = bottom;
                self.vertical = 0.;
            }
        }
        self.position.y = y;
        if self.grounded {
            self.vertical = 0.;
        }
        let from = self.position;
        let target = if direction == Vec3::ZERO {
            0.
        } else if run {
            4.2
        } else {
            1.6
        };
        self.speed += (target - self.speed).clamp(-24. * dt, 18. * dt);
        if direction != Vec3::ZERO {
            t.rotation = Quat::from_rotation_y(direction.x.atan2(direction.z)).to_array();
        }
        let forward = Quat::from_array(t.rotation) * Vec3::Z;
        for axis in [0, 2] {
            let mut candidate = self.position;
            candidate[axis] =
                (candidate[axis] + forward[axis] * self.speed * dt).clamp(-100_000., 100_000.);
            if !self.collides(candidate) {
                self.position = candidate;
            }
        }
        t.translation = self.position.to_array();
        self.animation
            .advance(dt, self.position.distance(from) / dt, !self.grounded);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rengine_assets::Motion;
    use rengine_core::{SceneEntity, SceneError, SceneOp, Shape};

    fn block(name: &str, shape: Shape, at: [f32; 3], scale: [f32; 3], solid: bool) -> SceneOp {
        let mut data = SceneEntity {
            components: Default::default(),
            gameplay: None,
            name: name.into(),
            shape,
            transform: Transform {
                translation: at,
                rotation: [0., 0., 0., 1.],
                scale,
            },
            color: [1.; 3],
        };
        data.components.collider = solid;
        SceneOp::SpawnEntity {
            entity: EntityUid::generate(),
            data,
        }
    }
    fn standing(x: f32, z: f32) -> Transform {
        Transform {
            translation: [x, 0.875, z],
            rotation: [0., 0., 0., 1.],
            scale: [0.6, 1.75, 0.4],
        }
    }

    #[test]
    fn walls_and_the_edge_of_the_meadow_stop_a_character() -> Result<(), SceneError> {
        let mut scene = ProjectSnapshot::default();
        let wall = block("Wall", Shape::Cube, [3., 1., 0.], [0.2, 2., 40.], true);
        scene.edit(&[wall])?;
        let (id, mesh) = (EntityUid::generate(), EntityUid::generate());
        let mut t = standing(0., 0.);
        let mut player = Player::bind(&scene, id, mesh, t);
        assert_eq!(player.spawn(), Some(player.position));
        for _ in 0..180 {
            player.step(1. / 60., Vec3::X, true, false, &mut t);
        }
        // The front of the wall is at 2.9, half a character away.
        assert!(
            (2.4..=2.64).contains(&t.translation[0]),
            "{}",
            t.translation[0]
        );
        assert_eq!(player.animation.motion(), Motion::Idle);
        let inside = Player::bind(&scene, id, mesh, standing(3., 0.));
        assert!(inside.spawn().is_some_and(|p| p.x != 3.));

        let size = [10., 1., 10.];
        let meadow = block(MEADOW, Shape::Cylinder, [0., -0.5, 0.], size, false);
        let mut open = ProjectSnapshot::default();
        open.edit(&[meadow])?;
        let mut t = standing(0., 0.);
        let mut player = Player::bind(&open, id, mesh, t);
        for _ in 0..600 {
            player.step(1. / 60., Vec3::Z, true, false, &mut t);
        }
        assert!(
            (4.5..4.7).contains(&t.translation[2]),
            "{}",
            t.translation[2]
        );
        Ok(())
    }
}
