//! Smooth pictures of what others do. The room sends up to twenty pictures per second, and
//! the editor draws more often than that, so everything moves towards the newest one.

use std::collections::{BTreeMap, BTreeSet};

use glam::{Quat, Vec3};
use rengine_collab::{change::Change, message::Presence};
use rengine_core::{EntityUid, SceneEntity, Transform};
use rengine_game::View;
use uuid::Uuid;

/// Time in which a picture covers about two thirds of the way.
const EASE: f32 = 0.06;
/// Way of an object that someone moved in one step.
const GLIDE: f32 = 0.26;
/// The object stays where it was dropped until its edit arrives.
const DROPPED: f32 = 0.5;
/// Colored frame around a fresh change.
pub(super) const PULSE: f32 = 1.6;
/// Way of the camera to another person.
const TRAVEL: f32 = 0.45;

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

fn blend(a: Transform, b: Transform, t: f32) -> Transform {
    let mix = |a: [f32; 3], b: [f32; 3]| Vec3::from(a).lerp(b.into(), t).to_array();
    Transform {
        translation: mix(a.translation, b.translation),
        rotation: Quat::from_array(a.rotation)
            .slerp(Quat::from_array(b.rotation), t)
            .normalize()
            .to_array(),
        scale: mix(a.scale, b.scale),
    }
}

/// Where someone is, as it is drawn.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Shown {
    pub eye: Vec3,
    pub target: Vec3,
    pub cursor: Option<Vec3>,
    moving: BTreeMap<EntityUid, Transform>,
    scene: String,
}

impl Shown {
    pub fn new(seen: &Presence) -> Self {
        Self {
            eye: seen.eye.into(),
            target: seen.target.into(),
            cursor: seen.cursor.map(Vec3::from),
            moving: seen.moving.iter().copied().collect(),
            scene: seen.scene.clone(),
        }
    }

    fn approach(&mut self, seen: &Presence, share: f32) {
        self.eye = self.eye.lerp(seen.eye.into(), share);
        self.target = self.target.lerp(seen.target.into(), share);
        self.cursor = seen.cursor.map(|goal| {
            let goal = Vec3::from(goal);
            self.cursor.map_or(goal, |now| now.lerp(goal, share))
        });
        self.moving = seen
            .moving
            .iter()
            .map(|&(id, goal)| {
                let now = self.moving.get(&id).copied();
                (id, now.map_or(goal, |now| blend(now, goal, share)))
            })
            .collect();
    }

    /// Camera with the same picture.
    pub fn view(&self) -> Option<View> {
        let back = self.eye - self.target;
        let distance = back.length();
        (distance > 0.01).then(|| View {
            pivot: self.target,
            distance,
            yaw: back.x.atan2(back.z).rem_euclid(std::f32::consts::TAU),
            pitch: (back.y / distance).clamp(-1., 1.).asin(),
        })
    }
}

/// An object on its way to its present place in the project.
#[derive(Clone, Copy, Debug)]
struct Glide {
    from: Transform,
    /// Negative while the object waits for its edit.
    age: f32,
}

/// Fresh change that is easy to overlook.
#[derive(Clone, Copy, Debug)]
pub(super) struct Pulse {
    pub by: Uuid,
    pub age: f32,
    /// Last place of an object that is gone.
    pub place: Option<Transform>,
}

#[derive(Clone, Copy, Debug)]
struct Travel {
    from: View,
    to: View,
    age: f32,
}

/// Everything in motion because of others.
#[derive(Default)]
pub(super) struct Motion {
    people: BTreeMap<Uuid, Shown>,
    glides: BTreeMap<EntityUid, Glide>,
    pub pulses: BTreeMap<EntityUid, Pulse>,
    travel: Option<Travel>,
}

impl Motion {
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// Something is on its way or about to fade.
    pub fn busy(&self) -> bool {
        !self.glides.is_empty() || !self.pulses.is_empty() || self.travel.is_some()
    }

    pub fn person(&self, id: Uuid) -> Option<&Shown> {
        self.people.get(&id)
    }

    /// Continue all movements. `place` finds an object of the open scene.
    pub fn advance<'a>(
        &mut self,
        dt: f32,
        scene: &str,
        seen: impl Iterator<Item = (Uuid, &'a Presence)>,
        place: impl Fn(EntityUid) -> Option<Transform>,
    ) {
        let share = 1. - (-dt.max(0.) / EASE).exp();
        let mut present = BTreeSet::new();
        for (who, seen) in seen {
            present.insert(who);
            match self.people.get_mut(&who) {
                Some(shown) if shown.scene == seen.scene => {
                    let before = shown.moving.clone();
                    shown.approach(seen, share);
                    for (id, pose) in before {
                        if !shown.moving.contains_key(&id) && seen.scene == scene {
                            // The edit usually follows a moment later.
                            let age = -DROPPED;
                            self.glides.insert(id, Glide { from: pose, age });
                        }
                    }
                }
                _ => {
                    self.people.insert(who, Shown::new(seen));
                }
            }
        }
        self.people.retain(|who, _| present.contains(who));
        self.glides.retain(|id, glide| {
            glide.age += dt;
            glide.age < GLIDE && place(*id).is_some()
        });
        self.pulses.retain(|_, pulse| {
            pulse.age += dt;
            pulse.age < PULSE
        });
        if let Some(travel) = &mut self.travel {
            travel.age += dt;
        }
    }

    /// Poses that differ from the project right now.
    pub fn poses(
        &self,
        scene: &str,
        place: impl Fn(EntityUid) -> Option<Transform>,
    ) -> BTreeMap<EntityUid, Transform> {
        let mut poses = BTreeMap::new();
        for (&id, glide) in &self.glides {
            if let Some(to) = place(id) {
                poses.insert(id, blend(glide.from, to, smooth(glide.age / GLIDE)));
            }
        }
        for shown in self.people.values().filter(|p| p.scene == scene) {
            let here = shown.moving.iter().filter(|(id, _)| place(**id).is_some());
            poses.extend(here.map(|(id, pose)| (*id, *pose)));
        }
        poses
    }

    /// Animate an edit that is part of the project already. `drawn` holds the poses of the
    /// last picture.
    pub fn changed(
        &mut self,
        by: Uuid,
        foreign: bool,
        scene: &str,
        changes: &[Change],
        drawn: &BTreeMap<EntityUid, Transform>,
    ) {
        for change in changes {
            let Change::Object {
                scene: place,
                id,
                before,
                after,
            } = change
            else {
                continue;
            };
            if place != scene {
                continue;
            }
            let pulse = |place| Pulse { by, age: 0., place };
            match (before.as_deref(), after.as_deref()) {
                (Some(before), Some(after)) => {
                    if before.transform != after.transform {
                        let from = *drawn.get(id).unwrap_or(&before.transform);
                        self.glides.insert(*id, Glide { from, age: 0. });
                    }
                    if foreign {
                        self.pulses.insert(*id, pulse(None));
                    }
                }
                (None, Some(after)) => {
                    self.glides.insert(*id, grow(after));
                    if foreign {
                        self.pulses.insert(*id, pulse(None));
                    }
                }
                (Some(before), None) => {
                    self.glides.remove(id);
                    if foreign && !before.components.hidden {
                        self.pulses.insert(*id, pulse(Some(before.transform)));
                    }
                }
                (None, None) => {}
            }
        }
    }

    /// Move the camera to another view.
    pub fn travel(&mut self, from: View, to: View) {
        self.travel = Some(Travel { from, to, age: 0. });
    }

    pub fn stay(&mut self) {
        self.travel = None;
    }

    pub fn traveling(&self) -> bool {
        self.travel.is_some()
    }

    /// Present view on the way. `goal` replaces the destination, for someone who moves on.
    pub fn camera(&mut self, goal: Option<View>) -> Option<View> {
        let travel = self.travel.as_mut()?;
        if let Some(goal) = goal {
            travel.to = goal;
        }
        let (from, to, t) = (travel.from, travel.to, smooth(travel.age / TRAVEL));
        if t >= 1. {
            self.travel = None;
            return Some(to);
        }
        let half = std::f32::consts::PI;
        let turn = (to.yaw - from.yaw + half).rem_euclid(2. * half) - half;
        Some(View {
            pivot: from.pivot.lerp(to.pivot, t),
            distance: from.distance + (to.distance - from.distance) * t,
            yaw: (from.yaw + turn * t).rem_euclid(2. * half),
            pitch: from.pitch + (to.pitch - from.pitch) * t,
        })
    }
}

/// A new object grows from its own center.
fn grow(object: &SceneEntity) -> Glide {
    let mut from = object.transform;
    from.scale = from.scale.map(|side| side * 0.35);
    Glide { from, age: 0. }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rengine_core::Shape;

    const HOME: Transform = Transform {
        translation: [0.; 3],
        rotation: [0., 0., 0., 1.],
        scale: [1.; 3],
    };

    fn at(x: f32) -> Transform {
        Transform {
            translation: [x, 0., 0.],
            ..HOME
        }
    }

    fn picture(eye: [f32; 3], moving: Vec<(EntityUid, Transform)>) -> Presence {
        Presence {
            scene: "Main".into(),
            eye,
            target: [0.; 3],
            cursor: None,
            selection: vec![],
            moving,
            activity: Default::default(),
            subject: None,
        }
    }

    fn cube(transform: Transform) -> SceneEntity {
        SceneEntity {
            components: Default::default(),
            gameplay: None,
            name: "Cube".into(),
            shape: Shape::Cube,
            transform,
            color: [1.; 3],
        }
    }

    #[test]
    fn pictures_that_arrive_rarely_move_smoothly_and_reach_the_newest_place() {
        let (who, id) = (Uuid::new_v4(), EntityUid::generate());
        let mut motion = Motion::default();
        let first = picture([0., 0., 10.], vec![(id, at(0.))]);
        let next = picture([4., 0., 10.], vec![(id, at(4.))]);
        let place = |_| Some(at(0.));
        motion.advance(0.016, "Main", [(who, &first)].into_iter(), place);
        let mut last = 0.;
        for _ in 0..60 {
            motion.advance(0.016, "Main", [(who, &next)].into_iter(), place);
            let x = motion.poses("Main", place)[&id].translation[0];
            assert!(x >= last && x - last < 1.2, "{last} to {x}");
            last = x;
        }
        assert!(last > 3.99);
        assert!(motion.person(who).is_some_and(|p| p.eye.x > 3.99));
        // The same objects in another scene stay where they are.
        assert!(motion.poses("Cave", place).is_empty());
        motion.advance(0.016, "Main", std::iter::empty(), place);
        assert!(motion.person(who).is_none());
    }

    #[test]
    fn a_dropped_object_waits_for_its_edit_instead_of_jumping_back() {
        let (who, id) = (Uuid::new_v4(), EntityUid::generate());
        let mut motion = Motion::default();
        let drag = picture([0.; 3], vec![(id, at(5.))]);
        let done = picture([0.; 3], vec![]);
        let old = |_| Some(at(0.));
        motion.advance(0.016, "Main", [(who, &drag)].into_iter(), old);
        motion.advance(0.016, "Main", [(who, &done)].into_iter(), old);
        assert_eq!(motion.poses("Main", old)[&id].translation[0], 5.);
        // The edit arrives with a slightly other end.
        let edit = [Change::Object {
            scene: "Main".into(),
            id,
            before: Some(Box::new(cube(at(0.)))),
            after: Some(Box::new(cube(at(6.)))),
        }];
        let drawn = motion.poses("Main", old);
        motion.changed(who, true, "Main", &edit, &drawn);
        let new = |_| Some(at(6.));
        motion.advance(0.13, "Main", [(who, &done)].into_iter(), new);
        let x = motion.poses("Main", new)[&id].translation[0];
        assert!((5.2..5.8).contains(&x), "{x}");
        motion.advance(0.2, "Main", [(who, &done)].into_iter(), new);
        assert!(motion.poses("Main", new).is_empty());
        assert!(motion.pulses.contains_key(&id));
        motion.advance(2., "Main", [(who, &done)].into_iter(), new);
        assert!(motion.pulses.is_empty());
    }

    #[test]
    fn the_camera_of_someone_else_can_be_reproduced() -> Result<(), &'static str> {
        for (yaw, pitch) in [(0.3, 0.4), (3.9, -0.7), (6.1, 1.2)] {
            let view = View {
                pivot: Vec3::new(2., 1., -3.),
                distance: 7.5,
                yaw,
                pitch,
            };
            let mut seen = picture(view.eye().to_array(), vec![]);
            seen.target = view.pivot.to_array();
            let copy = Shown::new(&seen).view().ok_or("no view")?;
            assert!((copy.yaw - yaw).abs() < 1e-3 && (copy.pitch - pitch).abs() < 1e-3);
            assert!((copy.eye() - view.eye()).length() < 1e-3);
        }
        let same = picture([0.; 3], vec![]);
        assert!(Shown::new(&same).view().is_none());
        Ok(())
    }

    #[test]
    fn the_camera_turns_the_short_way_and_arrives() -> Result<(), &'static str> {
        let mut motion = Motion::default();
        let from = View {
            yaw: 0.2,
            ..View::default()
        };
        let to = View {
            yaw: 6.1,
            ..View::default()
        };
        motion.travel(from, to);
        motion.advance(0.2, "Main", std::iter::empty(), |_| None);
        let half = motion.camera(None).ok_or("no travel")?;
        assert!(half.yaw < 0.2 || half.yaw > 6.1, "{}", half.yaw);
        motion.advance(0.4, "Main", std::iter::empty(), |_| None);
        assert_eq!(motion.camera(None), Some(to));
        assert!(!motion.traveling());
        Ok(())
    }
}
