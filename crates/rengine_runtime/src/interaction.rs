//! Viewport navigation, primitive picking and transient transform edits.

mod gizmo;
mod marker;
use gizmo::{Drag, Gizmo};

use std::collections::{BTreeMap, BTreeSet};

use egui::{Color32, CursorIcon, Key, Painter, PointerButton, Pos2, Rect, Response, Stroke, Vec2};
use glam::{DVec3, Mat4, Quat, Vec3, camera::rh};
use rengine_core::{EntityUid, ProjectSnapshot, Shape, Transform};
use rengine_ui::{Action, command_click};

const NEAR: f32 = 0.03;
const FAR: f32 = 8192.0;
const AXES: [(Vec3, &str, Color32); 3] = [
    (Vec3::X, "X", Color32::from_rgb(255, 117, 115)),
    (Vec3::Y, "Y", Color32::from_rgb(126, 231, 152)),
    (Vec3::Z, "Z", Color32::from_rgb(98, 176, 255)),
];

#[derive(Default)]
pub(crate) struct InteractionResult {
    pub(crate) actions: Vec<Action>,
    pub(crate) preview: Option<(EntityUid, Transform)>,
}

#[derive(Clone)]
pub(crate) struct Camera {
    pub(crate) fly: bool,
    pub(crate) tool: u8,
    pub(crate) local: bool,
    pub(crate) snap: bool,
    pivot: Vec3,
    distance: f32,
    yaw: f32,
    pitch: f32,
    drag: Option<Drag>,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            pivot: Vec3::Y,
            distance: 14.0,
            yaw: 25_f32.to_radians(),
            pitch: 26_f32.to_radians(),
            drag: None,
            fly: false,
            tool: 0,
            local: false,
            snap: false,
        }
    }
}

impl Camera {
    pub(crate) fn course() -> Self {
        Self {
            yaw: 0.,
            pitch: 0.83,
            distance: 16.,
            pivot: Vec3::ZERO,
            drag: None,
            fly: false,
            tool: 0,
            local: false,
            snap: false,
        }
    }
    /// Return to the first view without changing the selected tool.
    pub(crate) fn reset(&mut self) {
        *self = Self {
            tool: self.tool,
            local: self.local,
            snap: self.snap,
            ..Self::default()
        };
    }
    fn orientation(&self) -> Quat {
        Quat::from_rotation_y(self.yaw) * Quat::from_rotation_x(-self.pitch)
    }

    // Keep the diorama in view when the user narrows the central panel.
    fn slope(aspect: f32) -> f32 {
        0.33 * (1.5 / aspect).max(1.0)
    }

    pub(crate) fn view_projection(&self, aspect: f32) -> Mat4 {
        let aspect = aspect.max(0.001);
        let vertical_fov = 2.0 * Self::slope(aspect).atan();
        let forward = self.orientation() * Vec3::NEG_Z;
        let eye = self.pivot - forward * self.distance;
        rh::proj::directx::perspective(vertical_fov, aspect, NEAR, FAR)
            * rh::view::look_to_mat4(eye, forward, Vec3::Y)
    }

    pub(crate) fn focus(&mut self, transform: &Transform) {
        self.pivot = transform.translation.into();
        self.distance = (Vec3::from(transform.scale).max_element() * 2.6).max(0.3);
        self.drag = None;
    }

    pub(crate) fn follow(&mut self, position: Vec3) {
        self.pivot = position;
    }

    pub(crate) fn ground_direction(&self, direction: Vec3) -> Vec3 {
        Quat::from_rotation_y(self.yaw) * direction.normalize_or_zero()
    }

    /// Clicked point on the level the player walks on.
    pub(crate) fn ground_target(&self, viewport: &Response, height: f32) -> Option<Vec3> {
        if !viewport.clicked_by(PointerButton::Primary) {
            return None;
        }
        self.ray(viewport.rect, viewport.interact_pointer_pos()?)
            .plane(Vec3::Y * height, Vec3::Y)
    }
    fn ray(&self, rect: Rect, pos: Pos2) -> Ray {
        Self::ray_from(self.eye(), self.yaw, self.pitch, rect, pos)
    }
    fn ray_from(origin: Vec3, yaw: f32, pitch: f32, rect: Rect, pos: Pos2) -> Ray {
        let rot = Quat::from_rotation_y(yaw) * Quat::from_rotation_x(-pitch);
        let delta =
            (pos - rect.center()) * (2.0 * Self::slope(rect.aspect_ratio()) / rect.height());
        Ray {
            origin,
            direction: rot * Vec3::new(delta.x, -delta.y, -1.0).normalize(),
        }
    }

    pub(crate) fn from_marker(t: Transform) -> Self {
        let (yaw, pitch, _) = Quat::from_array(t.rotation).to_euler(glam::EulerRot::YXZ);
        let mut c = Self {
            yaw,
            pitch: (-pitch).clamp(-1.54, 1.54),
            ..Self::default()
        };
        c.pivot = Vec3::from(t.translation) + c.orientation() * Vec3::NEG_Z * c.distance;
        c
    }
    pub(crate) fn surface(
        &self,
        rect: Rect,
        pos: Pos2,
        project: &ProjectSnapshot,
    ) -> Option<(Option<EntityUid>, Vec3)> {
        let r = self.ray(rect, pos);
        r.pick(project)
            .map(|(id, _, p)| (Some(id), p))
            .or_else(|| r.plane(Vec3::ZERO, Vec3::Y).map(|p| (None, p)))
    }
    /// Object whose viewport symbol is below the pointer.
    pub(crate) fn marker_at(
        &self,
        rect: Rect,
        pos: Pos2,
        project: &ProjectSnapshot,
    ) -> Option<EntityUid> {
        let matrix = self.view_projection(rect.aspect_ratio());
        marker::pick(rect, matrix, project, pos).map(|(id, _)| id)
    }
    /// Draw the symbols of objects without a shape, moved to `poses` during a drag.
    pub(crate) fn draw_markers(
        &self,
        painter: &Painter,
        rect: Rect,
        project: &ProjectSnapshot,
        poses: &BTreeMap<EntityUid, Transform>,
        chosen: impl Fn(EntityUid) -> bool,
    ) {
        let matrix = self.view_projection(rect.aspect_ratio());
        marker::draw(painter, rect, matrix, project, poses, chosen);
    }
    pub(super) fn eye(&self) -> Vec3 {
        self.pivot + self.orientation() * Vec3::Z * self.distance
    }
    pub(super) fn pick_live(
        &self,
        rect: Rect,
        pos: Pos2,
        objects: impl Iterator<Item = (EntityUid, Shape, Transform)>,
    ) -> Option<EntityUid> {
        let ray = self.ray(rect, pos);
        objects
            .filter_map(|(id, shape, t)| Some((id, ray.intersect(shape, t)?)))
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|p| p.0)
    }
    pub(super) fn draw_drop(
        &self,
        ctx: &egui::Context,
        rect: Rect,
        point: Vec3,
        bounds: Option<Transform>,
    ) {
        let p = ctx.debug_painter().with_clip_rect(rect);
        let vp = self.view_projection(rect.aspect_ratio());
        let t = bounds.unwrap_or(Transform {
            translation: (point + Vec3::Y * 0.5).into(),
            scale: [1.; 3],
            rotation: Quat::IDENTITY.to_array(),
        });
        let project = |i: usize| {
            let sign = |b| if i & b == 0usize { -0.5 } else { 0.5 };
            let corner = Vec3::new(sign(1), sign(2), sign(4)) * Vec3::from(t.scale);
            let clip =
                vp * (Vec3::from(t.translation) + Quat::from_array(t.rotation) * corner).extend(1.);
            (clip.w > NEAR).then(|| {
                rect.center()
                    + Vec2::new(clip.x * rect.width(), -clip.y * rect.height()) * (0.5 / clip.w)
            })
        };
        for i in 0..8 {
            for bit in [1, 2, 4] {
                if i & bit == 0
                    && let (Some(a), Some(b)) = (project(i), project(i | bit))
                {
                    p.line_segment([a, b], (2., Color32::from_rgb(99, 229, 255)));
                }
            }
        }
    }
    fn navigate(&mut self, viewport: &Response, dt: f32, keyboard: bool) {
        if self.fly {
            if keyboard {
                viewport.ctx.input(|i| {
                    // Relative counts keep arriving at the cursor lock point.
                    let delta = i.pointer.motion().unwrap_or_default();
                    let eye = self.pivot + self.orientation() * Vec3::Z * self.distance;
                    self.yaw = (self.yaw - delta.x * 0.004).rem_euclid(std::f32::consts::TAU);
                    self.pitch = (self.pitch + delta.y * 0.004).clamp(-1.54, 1.54);
                    let rot = self.orientation();
                    let down = |k| f32::from(i.key_down(k));
                    let motion = rot
                        * Vec3::new(down(Key::D) - down(Key::A), 0., down(Key::S) - down(Key::W))
                        + Vec3::Y * (down(Key::Space) - f32::from(i.modifiers.shift));
                    self.pivot = eye - rot * Vec3::Z * self.distance
                        + motion.normalize_or_zero() * dt.clamp(0., 0.1) * 5.;
                });
            }
            return;
        }
        let delta = viewport.drag_delta();
        let orbit = viewport.dragged_by(PointerButton::Secondary);
        let pan = viewport.dragged_by(PointerButton::Middle);
        if orbit || pan {
            viewport.ctx.set_cursor_icon(CursorIcon::Grabbing);
        }
        if orbit {
            self.yaw -= delta.x * 0.006;
            self.pitch = (self.pitch + delta.y * 0.006).clamp(-1.54, 1.54);
        }
        let rot = self.orientation();
        if pan {
            let rect = viewport.rect;
            let units = 2.0 * Self::slope(rect.aspect_ratio()) * self.distance / rect.height();
            self.pivot += rot * Vec3::new(-delta.x, delta.y, 0.0) * units;
        }
        if viewport.hovered() {
            let scroll = viewport.ctx.input(|input| input.smooth_scroll_delta.y);
            self.distance = (self.distance * (-scroll * 0.003).exp()).clamp(0.15, 4000.0);
        }
        if keyboard && (viewport.hovered() || orbit) {
            viewport.ctx.input(|input| {
                let held = |key| u8::from(input.key_down(key)) as f32;
                let motion =
                    rot * Vec3::new(
                        held(Key::D) - held(Key::A),
                        0.0,
                        held(Key::S) - held(Key::W),
                    ) + Vec3::Y * (held(Key::E) - held(Key::Q));
                let speed = self.distance.clamp(1.5, 200.0)
                    * if input.modifiers.shift { 1.5 } else { 0.45 };
                self.pivot += motion.normalize_or_zero() * speed * dt.clamp(0.0, 0.1);
            });
        }
    }

    pub(crate) fn update(
        &mut self,
        viewport: &Response,
        project: &ProjectSnapshot,
        (selected, extra): (Option<EntityUid>, &BTreeSet<EntityUid>),
        playing: bool,
        dt: f32,
    ) -> InteractionResult {
        let mut result = InteractionResult::default();
        let rect = viewport.rect;
        let ctx = &viewport.ctx;
        if !rect.is_positive() {
            self.drag = None;
            return result;
        }
        let focused = ctx.input(|input| input.focused);
        let keyboard = focused
            && (viewport.has_focus() || !ctx.wants_keyboard_input())
            && !ctx.input(|i| i.modifiers.command || i.modifiers.alt);
        if !focused {
            self.fly = false;
            self.drag = None;
        } else if self.drag.is_none() {
            self.navigate(viewport, dt, keyboard);
        }
        let painter = ctx.layer_painter(viewport.layer_id).with_clip_rect(rect);
        draw_compass(&painter, self.orientation(), rect);
        if self.fly || playing {
            self.drag = None;
            return result;
        }

        let mut target = selected.and_then(|id| {
            project
                .entities()
                .get(&id)
                .filter(|e| !e.components.hidden && !e.components.locked)
                .map(|e| (id, e.transform))
        });
        if keyboard && ctx.input(|i| i.key_pressed(Key::Escape)) {
            if self.drag.take().is_none() && viewport.hovered() {
                result.actions.push(Action::Select(None));
            }
            return result;
        }
        let projection = self.view_projection(rect.aspect_ratio());
        let (eye, tool, local) = (self.eye(), self.tool, self.local);
        let widget = |t: Transform| Gizmo::new(rect, projection, eye, tool, &t, local);
        let started = viewport.drag_started_by(PointerButton::Primary);
        let origin = if started {
            ctx.input(|i| i.pointer.press_origin())
        } else {
            viewport.interact_pointer_pos()
        };
        if focused
            && (started || viewport.clicked())
            && let Some(pos) = origin
        {
            let ray = self.ray(rect, pos);
            // A click through a handle selects the underlying object. Only drags claim an axis.
            let grip = target
                .filter(|_| started)
                .and_then(|(_, t)| widget(t)?.hit(pos));
            let mut surface = None;
            if grip.is_none() {
                // Symbols are drawn above all shapes, so they also win the click.
                target = marker::pick(rect, projection, project, pos);
                if target.is_none()
                    && let Some((id, transform, point)) = ray.pick(project)
                {
                    target = Some((id, transform));
                    surface = Some(point);
                }
                let several = command_click(ctx);
                let action = match target.map(|(id, _)| id) {
                    Some(id) if several && !started => Some(Action::Toggle(id)),
                    // Dragging any selected object moves the whole selection.
                    Some(id) if started && (several || extra.contains(&id)) => {
                        Some(Action::Extend(id))
                    }
                    Some(id) if started && selected == Some(id) => None,
                    None if several => None,
                    id => Some(Action::Select(id)),
                };
                result.actions.extend(action);
            }
            if let Some((id, transform)) = target {
                if viewport.double_clicked() {
                    result.actions.push(Action::Focus(id));
                } else if started && !project.entities()[&id].components.locked {
                    self.drag = widget(transform).and_then(|gizmo| {
                        Drag::begin(id, transform, &gizmo, self.snap, (ray, pos), grip, surface)
                    });
                }
            }
        }

        if let Some(drag) = &mut self.drag {
            let released = viewport.drag_stopped_by(PointerButton::Primary);
            if (released || viewport.dragged_by(PointerButton::Primary))
                && target.is_some_and(|(id, t)| id == drag.id && t == drag.original)
                && let Some(pos) = ctx.input(|i| i.pointer.interact_pos())
            {
                let ray = Self::ray_from(eye, self.yaw, self.pitch, rect, pos);
                if let Some((t, text)) = drag.follow(ray, pos) {
                    ctx.set_cursor_icon(CursorIcon::Grabbing);
                    target = Some((drag.id, t));
                    if released {
                        if t != drag.original {
                            result.actions.push(Action::Transform(drag.id, t));
                        }
                    } else {
                        result.preview = target;
                        gizmo::value(&painter, rect, pos, text);
                    }
                }
            }
            if released || !viewport.dragged_by(PointerButton::Primary) {
                self.drag = None;
            }
        }
        if let Some((_, transform)) = target
            && let Some(gizmo) = widget(transform)
        {
            let hover = viewport.hover_pos().and_then(|p| gizmo.hit(p));
            if self.drag.is_none() && hover.is_some() {
                ctx.set_cursor_icon(CursorIcon::Grab);
            }
            let active = self.drag.as_ref().map_or(hover, |drag| drag.grip);
            gizmo.draw(&painter, active.map(|grip| grip.index));
        }
        result
    }
}

#[derive(Clone, Copy)]
struct Ray {
    origin: Vec3,
    direction: Vec3,
}

impl Ray {
    fn plane(self, point: Vec3, normal: Vec3) -> Option<Vec3> {
        let denom = self.direction.dot(normal);
        let distance = (point - self.origin).dot(normal) / denom;
        (denom.abs() > 1e-4 && (NEAR..FAR).contains(&distance))
            .then(|| self.origin + distance * self.direction)
    }

    fn pick(self, project: &ProjectSnapshot) -> Option<(EntityUid, Transform, Vec3)> {
        project
            .entities()
            .iter()
            .filter(|(_, d)| !d.components.hidden && !d.components.marker())
            .filter_map(|(id, data)| {
                let distance = self.intersect(data.shape, data.transform)?;
                Some((*id, data.transform, distance))
            })
            .min_by(|a, b| a.2.total_cmp(&b.2))
            .map(|(id, t, distance)| (id, t, self.origin + self.direction * distance as f32))
    }

    fn intersect(self, shape: Shape, transform: Transform) -> Option<f64> {
        // Transform both vectors into primitive space without normalizing the direction.
        // This keeps distances in world units even for non-uniformly scaled objects.
        let inverse = Quat::from_array(transform.rotation).conjugate();
        let scale = Vec3::from(transform.scale);
        let o = (inverse * (self.origin - Vec3::from(transform.translation)) / scale).as_dvec3();
        let d = (inverse * self.direction / scale).as_dvec3();
        let mut best = f64::INFINITY;
        let mut hit = |t: f64| {
            if (NEAR as f64..FAR as f64).contains(&t) {
                best = best.min(t);
            }
        };
        match shape {
            Shape::Cube | Shape::Mesh(_) => {
                let (mut near, mut far) = (f64::NEG_INFINITY, f64::INFINITY);
                for (p, v) in o.to_array().into_iter().zip(d.to_array()) {
                    if v == 0.0 {
                        if p.abs() > 0.5 {
                            return None;
                        }
                        continue;
                    }
                    let (a, b) = ((-0.5 - p) / v, (0.5 - p) / v);
                    near = near.max(a.min(b));
                    far = far.min(a.max(b));
                }
                if near <= far {
                    hit(near);
                    hit(far);
                }
            }
            Shape::Plane => {
                let t = -o.y / d.y;
                let p = o + d * t;
                if p.x.abs() <= 0.5 && p.z.abs() <= 0.5 {
                    hit(t);
                }
            }
            Shape::Sphere => {
                for t in roots(d.dot(d), o.dot(d), o.dot(o) - 0.25) {
                    hit(t);
                }
            }
            Shape::Cylinder | Shape::Cone => {
                let cone = shape == Shape::Cone;
                let radial = |v: DVec3| v.x * v.x + v.z * v.z;
                for y in [-0.5, 0.5] {
                    let t = (y - o.y) / d.y;
                    if (!cone || y < 0.0) && radial(o + d * t) <= 0.25 {
                        hit(t);
                    }
                }
                // Both surfaces have a radius linear in height, r(t) = r + t * dr.
                let (r, dr) = if cone {
                    (0.25 - 0.5 * o.y, -0.5 * d.y)
                } else {
                    (0.5, 0.0)
                };
                for t in roots(
                    radial(d) - dr * dr,
                    o.x * d.x + o.z * d.z - r * dr,
                    radial(o) - r * r,
                ) {
                    if (o.y + d.y * t).abs() <= 0.5 {
                        hit(t);
                    }
                }
            }
        }
        best.is_finite().then_some(best)
    }
}

// Solve a*t² + 2*b*t + c = 0. Non-finite candidates are discarded by the clip test.
fn roots(a: f64, b: f64, c: f64) -> [f64; 2] {
    if a.abs() < 1e-15 {
        return [-0.5 * c / b, f64::INFINITY];
    }
    let discriminant = (b * b - a * c).sqrt();
    [(-b - discriminant) / a, (-b + discriminant) / a]
}

fn draw_compass(painter: &Painter, orientation: Quat, rect: Rect) {
    if rect.width() < 220.0 || rect.height() < 140.0 {
        return;
    }
    let center = rect.right_top() + Vec2::new(-53.0, 53.0);
    let mut axes = AXES.map(|(axis, label, color)| (orientation.conjugate() * axis, label, color));
    axes.sort_by(|a, b| a.0.z.total_cmp(&b.0.z));
    for (dir, label, color) in axes {
        let delta = Vec2::new(dir.x, -dir.y) * 31.0;
        if delta.length() > 4.0 {
            painter.line_segment(
                [center - delta, center],
                Stroke::new(1.2_f32, color.gamma_multiply(0.4)),
            );
            painter.circle_filled(center - delta, 2.5, color.gamma_multiply(0.65));
        }
        painter.line_segment([center, center + delta], Stroke::new(1.7_f32, color));
        painter.circle_filled(center + delta, 8.5, color);
        painter.text(
            center + delta,
            egui::Align2::CENTER_CENTER,
            label,
            egui::FontId::proportional(11.0),
            Color32::from_rgb(17, 24, 31),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Context, Event, RawInput, Sense, pos2, vec2};
    use rengine_core::{OpBatch, SceneEntity, SceneError, SceneOp};
    use uuid::Uuid;

    const IDENTITY: Transform = Transform {
        translation: [0.0; 3],
        rotation: [0.0, 0.0, 0.0, 1.0],
        scale: [1.0; 3],
    };

    #[test]
    fn picking_ray_inverts_projection_inside_an_offset_panel() {
        let camera = Camera::default();
        for size in [vec2(940.0, 540.0), vec2(400.0, 600.0)] {
            let rect = Rect::from_min_size(pos2(226.0, 54.0), size);
            let matrix = camera.view_projection(rect.aspect_ratio());
            for point in [camera.pivot, Vec3::new(-1.0, 2.0, 1.0)] {
                let ndc = matrix.project_point3(point);
                let screen = rect.center() + vec2(ndc.x, -ndc.y) * size * 0.5;
                let ray = camera.ray(rect, screen);
                let to_point = point - ray.origin;
                assert!(to_point.cross(ray.direction).length() < 1e-4);
                assert!(to_point.dot(ray.direction) > 0.0);
            }
        }
    }

    #[test]
    fn pick_primitives_in_world_distance_even_after_rotation_and_scaling() {
        let ray = Ray {
            origin: Vec3::Z * 5.0,
            direction: Vec3::NEG_Z,
        };
        for shape in [Shape::Cube, Shape::Sphere, Shape::Cylinder] {
            assert_eq!(ray.intersect(shape, IDENTITY), Some(4.5));
        }
        assert_eq!(ray.intersect(Shape::Cone, IDENTITY), Some(4.75));
        assert_eq!(ray.intersect(Shape::Plane, IDENTITY), None);
        let scaled = Transform {
            rotation: Quat::from_rotation_y(std::f32::consts::FRAC_PI_2).to_array(),
            scale: [4.0, 0.1, 0.8],
            ..IDENTITY
        };
        assert!(
            ray.intersect(Shape::Cube, scaled)
                .is_some_and(|t| (t - 3.0).abs() < 1e-5)
        );
        let down = Ray {
            origin: Vec3::Y * 3.0,
            direction: Vec3::NEG_Y,
        };
        assert_eq!(down.intersect(Shape::Plane, IDENTITY), Some(3.0));
        assert_eq!(down.intersect(Shape::Cylinder, IDENTITY), Some(2.5));
        let miss = Ray {
            origin: Vec3::new(0.48, 0.48, 2.0),
            ..ray
        };
        assert_eq!(miss.intersect(Shape::Sphere, IDENTITY), None);
        assert_eq!(miss.intersect(Shape::Cone, IDENTITY), None);
    }

    #[test]
    fn pointer_drag_previews_then_commits_once_and_cannot_edit_in_play() -> Result<(), SceneError> {
        let mut project = ProjectSnapshot::default();
        let mut camera = Camera::default();
        let id = EntityUid::generate();
        project.apply(&OpBatch {
            batch_id: Uuid::new_v4(),
            base_revision: 0,
            ops: vec![SceneOp::SpawnEntity {
                entity: id,
                data: SceneEntity {
                    components: Default::default(),
                    gameplay: None,
                    name: "Target".into(),
                    shape: Shape::Cube,
                    transform: Transform {
                        translation: camera.pivot.into(),
                        ..IDENTITY
                    },
                    color: [1.0; 3],
                },
            }],
        })?;
        let ctx = Context::default();
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(800.0, 500.0));
        let mut frame = |events, playing| {
            let mut result = InteractionResult::default();
            let input = RawInput {
                screen_rect: Some(rect),
                events,
                ..RawInput::default()
            };
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let viewport =
                        ui.interact(rect, ui.id().with("viewport"), Sense::click_and_drag());
                    let selection = (Some(id), &BTreeSet::new());
                    result = camera.update(&viewport, &project, selection, playing, 1.0 / 60.0);
                });
            });
            result
        };
        let button = |pos, pressed| Event::PointerButton {
            pos,
            pressed,
            button: PointerButton::Primary,
            modifiers: egui::Modifiers::NONE,
        };
        let start = rect.center();
        let end = start + vec2(30.0, 10.0);
        frame(vec![Event::PointerMoved(start)], false);
        frame(vec![button(start, true)], false);
        let preview = frame(vec![Event::PointerMoved(end)], false);
        // The object is already selected, so the drag leaves the selection alone.
        assert!(preview.actions.is_empty());
        let (_, moved) = preview.preview.ok_or(SceneError::MissingEntity)?;
        assert_eq!(moved.translation[1], 1.0);
        let commit = frame(vec![button(end, false)], false);
        assert_eq!(commit.actions, vec![Action::Transform(id, moved)]);
        assert!(commit.preview.is_none());
        assert!(frame(vec![], false).actions.is_empty());
        frame(vec![Event::PointerMoved(start), button(start, true)], true);
        let blocked = frame(vec![Event::PointerMoved(end)], true);
        assert!(blocked.actions.is_empty() && blocked.preview.is_none());
        assert!(frame(vec![button(end, false)], true).actions.is_empty());
        Ok(())
    }
}
