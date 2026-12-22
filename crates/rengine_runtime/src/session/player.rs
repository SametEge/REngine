//! Kinematic upright cylinder against static scene bounds at fixed simulation ticks.
use glam::{Mat3, Quat, Vec2, Vec3};
use rengine_assets::Locomotion;
use rengine_core::{EntityUid, ProjectSnapshot, Transform};

struct Block {
    center: Vec3,
    half: Vec3,
}

pub(super) struct Player {
    pub mesh: EntityUid,
    pub animation: Locomotion,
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
                data.name == "Landscape / Meadow" && data.shape == rengine_core::Shape::Cylinder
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

    pub(super) fn spawn(&self) -> Option<Vec3> {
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
    use crate::starter;
    use rengine_assets::Motion;
    use rengine_core::SceneError;
    #[test]
    fn player_finds_open_ground_stops_at_crate_and_lands_on_it() -> Result<(), SceneError> {
        let scene = starter::build()?.project;
        let mut t = Transform {
            translation: [2.04, starter::GROUND + 0.875, 0.87],
            rotation: [0., 0., 0., 1.],
            scale: [0.6, 1.75, 0.4],
        };
        let id = EntityUid::generate();
        let mesh = EntityUid::generate();
        let blocked = Player::bind(&scene, id, mesh, t);
        assert!(blocked.collides(blocked.position));
        let spot = blocked.spawn().ok_or(SceneError::MissingEntity)?;
        assert!(!blocked.collides(spot));
        t.translation[2] = 2.4;
        let mut player = Player::bind(&scene, id, mesh, t);
        for _ in 0..120 {
            player.step(1. / 60., Vec3::NEG_Z, true, false, &mut t);
        }
        assert!(t.translation[2] > 1.5 && t.translation[2] < 1.8);
        assert_eq!(player.animation.motion(), Motion::Idle);
        for i in 0..90 {
            player.step(
                1. / 60.,
                if i < 33 { Vec3::NEG_Z } else { Vec3::ZERO },
                false,
                i == 0,
                &mut t,
            );
        }
        assert!(player.grounded);
        assert!((player.position.y - starter::GROUND - 0.875 - 0.74).abs() < 0.001);
        assert_eq!(player.animation.motion(), Motion::Idle);
        Ok(())
    }
}
