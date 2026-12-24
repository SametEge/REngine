//! Viewport navigation, primitive picking and transient transform edits.

mod gizmo;
mod marker;
use gizmo::{Drag, Gizmo};

use std::collections::{BTreeMap, BTreeSet};

use egui::{Color32, CursorIcon, Key, Painter, PointerButton, Pos2, Rect, Response, Stroke, Vec2};
use glam::{Mat4, Quat, Vec3};
use rengine_core::{EntityUid, ProjectSnapshot, Shape, Transform};
use rengine_game::{NEAR, Ray, View};
use rengine_ui::{Action, command_click};

const AXES: [(Vec3, &str, Color32); 3] = [
    (Vec3::X, "X", Color32::from_rgb(255, 117, 115)),
    (Vec3::Y, "Y", Color32::from_rgb(126, 231, 152)),
    (Vec3::Z, "Z", Color32::from_rgb(98, 176, 255)),
];

/// Space around the center of the selection that its upper handle needs.
pub(crate) const HANDLE: Vec2 = Vec2::new(9.0, gizmo::LENGTH + 8.0);

#[derive(Default)]
pub(crate) struct InteractionResult {
    pub(crate) actions: Vec<Action>,
    pub(crate) preview: Option<(EntityUid, Transform)>,
}

#[derive(Clone, Default)]
pub(crate) struct Camera {
    pub(crate) fly: bool,
    pub(crate) tool: u8,
    pub(crate) local: bool,
    pub(crate) snap: bool,
    pub(crate) view: View,
    /// Nothing in the scene may be moved.
    pub(crate) look_only: bool,
    /// Objects that someone else moves right now.
    pub(crate) taken: BTreeSet<EntityUid>,
    drag: Option<Drag>,
}

/// Points of a panel as the camera counts them.
fn point(v: Vec2) -> glam::Vec2 {
    glam::Vec2::new(v.x, v.y)
}

impl Camera {
    /// Look at the scene from `view` with the first tool.
    pub(crate) fn at(view: View) -> Self {
        Self {
            view,
            ..Self::default()
        }
    }
    /// Return to `view`, the first one of the scene, without changing the selected tool.
    pub(crate) fn reset(&mut self, view: View) {
        *self = Self {
            tool: self.tool,
            local: self.local,
            snap: self.snap,
            ..Self::at(view)
        };
    }
    pub(crate) fn view_projection(&self, aspect: f32) -> Mat4 {
        self.view.view_projection(aspect)
    }

    pub(crate) fn focus(&mut self, transform: &Transform) {
        self.view.pivot = transform.translation.into();
        self.view.distance = (Vec3::from(transform.scale).max_element() * 2.6).max(0.3);
        self.drag = None;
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
        self.view.ray(point(rect.size()), point(pos - rect.min))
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
    #[cfg(test)]
    pub(super) fn eye(&self) -> Vec3 {
        self.view.eye()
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
                    let view = &mut self.view;
                    let eye = view.eye();
                    view.yaw = (view.yaw - delta.x * 0.004).rem_euclid(std::f32::consts::TAU);
                    view.pitch = (view.pitch + delta.y * 0.004).clamp(-1.54, 1.54);
                    let rot = view.orientation();
                    let down = |k| f32::from(i.key_down(k));
                    let motion = rot
                        * Vec3::new(down(Key::D) - down(Key::A), 0., down(Key::S) - down(Key::W))
                        + Vec3::Y * (down(Key::Space) - f32::from(i.modifiers.shift));
                    view.pivot = eye - rot * Vec3::Z * view.distance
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
        let view = &mut self.view;
        if orbit {
            view.orbit(point(delta));
        }
        let rot = view.orientation();
        if pan {
            let rect = viewport.rect;
            let units = 2.0 * View::slope(rect.aspect_ratio()) * view.distance / rect.height();
            view.pivot += rot * Vec3::new(-delta.x, delta.y, 0.0) * units;
        }
        if viewport.hovered() {
            view.zoom(viewport.ctx.input(|input| input.smooth_scroll_delta.y));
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
                let speed = view.distance.clamp(1.5, 200.0)
                    * if input.modifiers.shift { 1.5 } else { 0.45 };
                view.pivot += motion.normalize_or_zero() * speed * dt.clamp(0.0, 0.1);
            });
        }
    }

    fn movable(&self, id: EntityUid) -> bool {
        !self.look_only && !self.taken.contains(&id)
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
        draw_compass(&painter, self.view.orientation(), rect);
        if self.fly || playing {
            self.drag = None;
            return result;
        }

        let mut target = selected.and_then(|id| {
            project
                .entities()
                .get(&id)
                .filter(|e| !e.components.hidden && !e.components.locked)
                .filter(|_| self.movable(id))
                .map(|e| (id, e.transform))
        });
        if keyboard && ctx.input(|i| i.key_pressed(Key::Escape)) {
            if self.drag.take().is_none() && viewport.hovered() {
                result.actions.push(Action::Select(None));
            }
            return result;
        }
        let projection = self.view_projection(rect.aspect_ratio());
        let (view, tool, local) = (self.view, self.tool, self.local);
        let eye = view.eye();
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
                } else if started && !project.entities()[&id].components.locked && self.movable(id)
                {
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
                let ray = view.ray(point(rect.size()), point(pos - rect.min));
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
        if let Some((id, transform)) = target
            && !self.look_only
            && !self.taken.contains(&id)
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
            for point in [camera.view.pivot, Vec3::new(-1.0, 2.0, 1.0)] {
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
                        translation: camera.view.pivot.into(),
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
