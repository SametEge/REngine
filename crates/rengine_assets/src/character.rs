//! In-place biped clips retargeted to bind-space pivots. Root travel belongs
//! exclusively to the fixed-step character controller.
use crate::{
    Model, ModelError, ModelVertex,
    glb::{Document, Kind, Primitive},
};
use ModelError::Character as Invalid;
use glam::{Mat4, Quat, Vec3};

/// Target clip selected by the player controller.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Motion {
    /// Relaxed breathing.
    #[default]
    Idle,
    /// Alternating steps.
    Walk,
    /// Longer stride, stronger knee and elbow flexion.
    Run,
    /// Airborne tuck.
    Jump,
}

/// Blends the gait parameters while preserving foot phase across speed changes.
#[derive(Default, Clone, Copy, PartialEq)]
pub struct Locomotion {
    motion: Motion,
    phase: f32,
    breath: f32,
    moving: f32,
    running: f32,
    airborne: f32,
}

impl Locomotion {
    /// Current target, including during a transition.
    pub fn motion(self) -> Motion {
        self.motion
    }

    /// Advance from actual horizontal travel speed in meters per second.
    pub fn advance(&mut self, seconds: f32, speed: f32, airborne: bool) {
        if !seconds.is_finite() || !speed.is_finite() {
            return;
        }
        let seconds = seconds.clamp(0., 0.25);
        let speed = speed.clamp(0., 100.);
        self.motion = if airborne {
            Motion::Jump
        } else if speed > 2.2 {
            Motion::Run
        } else if speed > 0.01 {
            Motion::Walk
        } else {
            Motion::Idle
        };
        let blend = (seconds * 12.).min(1.);
        let approach = |v: &mut f32, target: bool| *v += (f32::from(target) - *v) * blend;
        approach(
            &mut self.moving,
            matches!(self.motion, Motion::Walk | Motion::Run),
        );
        approach(&mut self.running, self.motion == Motion::Run);
        approach(&mut self.airborne, airborne);
        let tau = std::f32::consts::TAU;
        self.phase = (self.phase + tau * seconds * speed / (1.5 + self.running * 1.1)) % tau;
        self.breath = (self.breath + tau * seconds / 3.2) % tau;
    }
}

// Body, then thigh, shin, upper arm and forearm for each side. Fingers and
// toes follow the distal bone. The source skin still controls the blend.
const BONES: usize = 9;
struct Skin {
    bones: [u8; 4],
    weights: [f32; 4],
}

#[derive(Default)]
pub(crate) struct Rig {
    skin: Vec<Skin>,
    pivots: [Vec3; BONES],
    source: Option<usize>,
    nodes: Vec<usize>,
    mapped: Vec<u8>,
}

fn bone(name: &str) -> usize {
    let name = name.to_ascii_lowercase().replace(['_', '-', '.', ' '], "");
    let offset = if name.contains("left") || name.starts_with('l') {
        0
    } else if name.contains("right") || name.starts_with('r') {
        4
    } else {
        return 0;
    };
    let key = name.replace("left", "").replace("right", "");
    offset
        + if key.ends_with("upleg") || key.ends_with("thigh") || key.ends_with("upperleg") {
            1
        } else if key.ends_with("leg")
            || key.ends_with("calf")
            || key.ends_with("shin")
            || key.ends_with("knee")
        {
            2
        } else if key.ends_with("forearm") || key.ends_with("lowerarm") || key.ends_with("elbow") {
            4
        } else if key.ends_with("arm") {
            3
        } else {
            return 0;
        }
}

impl Rig {
    pub fn bind(
        &mut self,
        doc: &Document,
        bin: &[u8],
        source: Option<usize>,
        primitive: &Primitive,
        world: Mat4,
        vertices: &[ModelVertex],
    ) -> Result<(), ModelError> {
        let a = &primitive.attributes;
        if a.extra_weights.is_some() || (!self.skin.is_empty() && self.source != source) {
            return Err(Invalid);
        }
        let Some(index) = source else {
            if !doc.skins.is_empty() || a.joints.is_some() || a.weights.is_some() {
                return Err(Invalid);
            }
            return Ok(());
        };
        if self.source.is_none() {
            let skeleton = doc.skins.get(index).ok_or(Invalid)?;
            let inverse = doc.stream(bin, skeleton.inverse, Kind::Matrix)?;
            if inverse.count != skeleton.joints.len() || !(9..=256).contains(&inverse.count) {
                return Err(Invalid);
            }
            let mut parent = vec![None; doc.nodes.len()];
            for (i, n) in doc.nodes.iter().enumerate() {
                for &child in &n.children {
                    if parent.get_mut(child).ok_or(Invalid)?.replace(i).is_some() {
                        return Err(Invalid);
                    }
                }
            }
            let mut groups = vec![0; doc.nodes.len()];
            let mut found = [false; BONES];
            for (i, &id) in skeleton.joints.iter().enumerate() {
                let joint = doc.nodes.get(id).ok_or(Invalid)?;
                if self.nodes.contains(&id) {
                    return Err(Invalid);
                }
                self.nodes.push(id);
                let m = Mat4::from_cols_array(&inverse.vector(i)?);
                if !m.determinant().is_normal() || !m.row(3).abs_diff_eq(glam::Vec4::W, 0.0001) {
                    return Err(Invalid);
                }
                let pos = (world * m.inverse()).transform_point3(Vec3::ZERO);
                if !pos.is_finite() {
                    return Err(Invalid);
                }
                let k = bone(joint.name.as_deref().unwrap_or_default());
                if k != 0 {
                    if found[k] {
                        return Err(Invalid);
                    }
                    self.pivots[k] = pos;
                    found[k] = true;
                    groups[id] = k as u8;
                }
            }
            if !found[1..].iter().all(|b| *b) {
                return Err(Invalid);
            }
            for &id in &self.nodes {
                let mut p = parent[id];
                let mut ancestor = 0;
                for _ in 0..parent.len() {
                    let Some(i) = p else { break };
                    if groups[i] != 0 {
                        ancestor = groups[i];
                        break;
                    }
                    p = parent[i];
                }
                let group = groups[id];
                if matches!(group, 2 | 4 | 6 | 8) && ancestor != group - 1 {
                    return Err(Invalid);
                }
                self.mapped.push(if group == 0 { ancestor } else { group });
            }
            self.source = source;
        }
        let joint = doc.stream(bin, a.joints.ok_or(Invalid)?, Kind::Joints)?;
        let weight = doc.stream(bin, a.weights.ok_or(Invalid)?, Kind::Weights)?;
        if joint.count != vertices.len() || weight.count != vertices.len() {
            return Err(Invalid);
        }
        for i in 0..vertices.len() {
            let mut bones = [0; 4];
            for (slot, id) in bones.iter_mut().zip(joint.joints(i)?) {
                *slot = *self.mapped.get(id).ok_or(Invalid)?;
            }
            let weights = weight.vector::<4>(i)?;
            let sum = weights.iter().sum::<f32>();
            if weights.iter().any(|x| !(0.0..=1.).contains(x)) || (sum - 1.).abs() > 0.02 {
                return Err(Invalid);
            }
            self.skin.push(Skin {
                bones,
                weights: weights.map(|w| w / sum),
            });
        }
        Ok(())
    }

    pub fn finish(&mut self, vertices: &[ModelVertex], visited: &[bool]) -> Result<(), ModelError> {
        if self.nodes.iter().any(|id| !visited[*id]) {
            return Err(Invalid);
        }
        let mut lo = Vec3::splat(f32::MAX);
        let mut hi = Vec3::splat(f32::MIN);
        for v in vertices {
            let pt = Vec3::from(v.position);
            lo = lo.min(pt);
            hi = hi.max(pt);
        }
        let size = hi - lo;
        let h = size.y;
        if !h.is_normal()
            || !(0.15..=1.35).contains(&(size.x / h))
            || !(0.04..=0.75).contains(&(size.z / h))
        {
            return Err(Invalid);
        }
        let center = lo + size * 0.5;
        if self.source.is_some() {
            for p in &mut self.pivots[1..] {
                *p = (*p - center) / h;
                if p.abs().max_element() > 0.7 {
                    return Err(Invalid);
                }
            }
            for i in [1, 5] {
                if self.pivots[i].y <= self.pivots[i + 1].y
                    || self.pivots[i + 2].y <= self.pivots[i].y
                {
                    return Err(Invalid);
                }
            }
        } else {
            // Local auto-bind for a symmetric relaxed A-pose when remote rigging
            // is unavailable. Distances and joint ramps are fractions of height.
            for (k, sign) in [(1, 1.), (5, -1.)] {
                self.pivots[k] = Vec3::new(sign * 0.059, 0., 0.);
                self.pivots[k + 1] = Vec3::new(sign * 0.059, -0.235, 0.);
                self.pivots[k + 2] = Vec3::new(sign * 0.102, 0.295, 0.);
                self.pivots[k + 3] = Vec3::new(sign * 0.19, 0.145, 0.);
            }
            for v in vertices {
                let p = (Vec3::from(v.position) - center) / h;
                let k = if p.x > 0. { 1 } else { 5 };
                let (a, b, t) = if p.x.abs() > 0.126 && p.y > -0.11 {
                    (k + 2, k + 3, (0.18 - p.y) / 0.07)
                } else if p.y < -0.06 {
                    (k, k + 1, (-0.196 - p.y) / 0.08)
                } else {
                    (0, k, (0.035 - p.y) / 0.095)
                };
                let t = t.clamp(0., 1.);
                self.skin.push(Skin {
                    bones: [a, b, 0, 0],
                    weights: [1. - t, t, 0., 0.],
                });
            }
        }
        let mut used = [false; BONES];
        for s in &self.skin {
            for (bone, w) in s.bones.iter().zip(s.weights) {
                if w > 0.05 {
                    used[*bone as usize] = true;
                }
            }
        }
        if !used.iter().all(|b| *b) {
            return Err(Invalid);
        }
        Ok(())
    }

    fn pose(&self, state: Locomotion) -> [Mat4; BONES] {
        let mut pose = [Mat4::IDENTITY; BONES];
        let rotate = |k: usize, q: Quat| {
            let p = self.pivots[k];
            Mat4::from_rotation_translation(q, p - q * p)
        };
        let breath = state.breath.sin() * 0.018;
        let stride = state.moving * (0.43 + 0.32 * state.running);
        pose[0] = Mat4::from_rotation_x(breath + state.running * 0.12);
        for (i, sign) in [(1, 1.), (5, -1.)] {
            let swing = sign * state.phase.sin() * stride;
            let lift = (sign * state.phase.cos()).max(0.) * stride;
            let knee = lift * 1.55 + state.airborne * 0.68;
            pose[i] = rotate(i, Quat::from_rotation_x(-swing - knee * 0.50));
            pose[i + 1] = pose[i] * rotate(i + 1, Quat::from_rotation_x(knee));
            let arm = self.pivots[i + 2];
            let elbow = self.pivots[i + 3];
            let spread = (elbow.x - arm.x).atan2(arm.y - elbow.y);
            let relax =
                Quat::from_rotation_z(-spread + arm.x.signum() * (0.15 + state.airborne * 0.65));
            pose[i + 2] =
                pose[0] * rotate(i + 2, Quat::from_rotation_x(swing + 0.12 + breath) * relax);
            pose[i + 3] =
                pose[i + 2] * rotate(i + 3, Quat::from_rotation_x(-0.2 - state.running * 0.8));
        }
        pose
    }
}

impl Model {
    /// Additional memory for the skin bindings.
    pub fn skin_bytes(&self) -> usize {
        self.rig
            .as_ref()
            .map_or(0, |rig| std::mem::size_of_val(rig.skin.as_slice()))
    }

    /// Sample a looping pose into reusable staging storage, preserving the source mesh.
    pub fn animate(&self, state: Locomotion, out: &mut Vec<ModelVertex>) {
        out.clear();
        let Some(rig) = &self.rig else { return };
        let pose = rig.pose(state);
        let size = Vec3::from(self.size()) / self.size()[1];
        out.extend(self.vertices().iter().zip(&rig.skin).map(|(v, s)| {
            let p = Vec3::from(v.position) * size;
            let n = Vec3::from(v.normal) / size;
            let mut position = Vec3::ZERO;
            let mut normal = Vec3::ZERO;
            for (k, w) in s.bones.iter().zip(s.weights) {
                if w > 0. {
                    let m = pose[*k as usize];
                    position += m.transform_point3(p) * w;
                    normal += m.transform_vector3(n) * w;
                }
            }
            ModelVertex {
                position: (position / size).to_array(),
                normal: (normal * size).normalize_or_zero().to_array(),
                ..*v
            }
        }));
    }
}
