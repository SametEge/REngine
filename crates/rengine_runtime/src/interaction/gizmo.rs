//! Handles for moving, turning and scaling an object, and the drag that follows them.

use egui::{Align2, Color32, FontId, Painter, Pos2, Rect, Stroke, StrokeKind, Vec2, vec2};
use glam::{Mat4, Quat, Vec3};
use rengine_core::{EntityUid, Transform};
use rengine_game::Ray;

use super::AXES;

pub(super) const ROTATE: u8 = 1;
pub(super) const SCALE: u8 = 2;
/// Screen length of an arrow and radius of a ring, in points.
pub(super) const LENGTH: f32 = 64.0;
const RING: usize = 72;
/// Snapped positions and sizes, in meters.
const STEP: f32 = 0.25;
const TURN: f32 = 15.0;

pub(super) struct Gizmo {
    tool: u8,
    center: Pos2,
    /// World length of a handle at this distance.
    reach: f32,
    handles: [Handle; 3],
}

struct Handle {
    axis: Vec3,
    /// Handle on screen, foreshortened like the axis.
    arrow: Vec2,
    /// Outline of the turning circle. The flag marks the side facing the camera.
    ring: Vec<(Pos2, bool)>,
}

/// The handle below the pointer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Grip {
    pub index: usize,
    axis: Vec3,
    /// Screen movement for one handle length, or for one radian on a ring.
    along: Vec2,
}

fn segment_distance(pos: Pos2, a: Pos2, b: Pos2) -> f32 {
    let along = b - a;
    let t = ((pos - a).dot(along) / along.length_sq().max(f32::MIN_POSITIVE)).clamp(0.0, 1.0);
    (pos - a - along * t).length()
}

impl Gizmo {
    pub(super) fn new(
        rect: Rect,
        matrix: Mat4,
        eye: Vec3,
        tool: u8,
        transform: &Transform,
        local: bool,
    ) -> Option<Self> {
        let position = Vec3::from(transform.translation);
        // Sizes exist only along the axes of the object itself.
        let rotation = if local || tool == SCALE {
            Quat::from_array(transform.rotation)
        } else {
            Quat::IDENTITY
        };
        let clip = matrix * position.extend(1.0);
        if clip.w <= 0.0 || !(0.0..=clip.w).contains(&clip.z) {
            return None;
        }
        let ndc = clip.truncate() / clip.w;
        let screen = |p: Vec3| Vec2::new(p.x * rect.width(), -p.y * rect.height()) * 0.5;
        let center = rect.center() + screen(ndc);
        if !rect.contains(center) {
            return None;
        }
        let world_to_screen = matrix.row(1).truncate().length() * rect.height();
        let reach = clip.w * 2.0 * LENGTH / world_to_screen;
        let to_eye = (eye - position).normalize_or_zero();
        let handles = AXES.map(|(axis, _, _)| {
            let axis = rotation * axis;
            // Derivative of the perspective divide keeps each handle a constant screen size.
            let v = matrix * axis.extend(0.0);
            let arrow = screen(v.truncate() - ndc * v.w) * (reach / clip.w);
            let mut ring = vec![];
            if tool == ROTATE {
                let u = axis.any_orthonormal_vector();
                let v = axis.cross(u);
                ring.extend((0..=RING).map(|n| {
                    let (sin, cos) = (n as f32 / RING as f32 * std::f32::consts::TAU).sin_cos();
                    let direction = u * cos + v * sin;
                    let point = matrix.project_point3(position + direction * reach);
                    // A ring that faces the camera is visible all the way around.
                    (rect.center() + screen(point), direction.dot(to_eye) > -0.12)
                }));
            }
            Handle { axis, arrow, ring }
        });
        Some(Self {
            tool,
            center,
            reach,
            handles,
        })
    }

    pub(super) fn hit(&self, pos: Pos2) -> Option<Grip> {
        let mut nearest = 7.0;
        let mut grip = None;
        for (index, handle) in self.handles.iter().enumerate() {
            let axis = handle.axis;
            for pair in handle.ring.windows(2) {
                let ((a, front), (b, _)) = (pair[0], pair[1]);
                let distance = segment_distance(pos, a, b);
                if front && distance < nearest {
                    nearest = distance;
                    let along = (b - a) * (RING as f32 / std::f32::consts::TAU);
                    grip = Some(Grip { index, axis, along });
                }
            }
            if self.tool != ROTATE
                && handle.arrow.length() > 14.0
                && (pos - self.center).length() >= 9.0
            {
                let distance = segment_distance(pos, self.center, self.center + handle.arrow);
                if distance < nearest {
                    nearest = distance;
                    let along = handle.arrow;
                    grip = Some(Grip { index, axis, along });
                }
            }
        }
        grip
    }

    pub(super) fn draw(&self, painter: &Painter, highlighted: Option<usize>) {
        let halo = Color32::from_black_alpha(125);
        for (index, handle) in self.handles.iter().enumerate() {
            let color = if Some(index) == highlighted {
                Color32::WHITE
            } else {
                AXES[index].2
            };
            for pair in handle.ring.windows(2) {
                let ((a, front), (b, _)) = (pair[0], pair[1]);
                if front {
                    painter.line_segment([a, b], Stroke::new(4.5_f32, halo));
                }
            }
            for pair in handle.ring.windows(2) {
                let ((a, front), (b, _)) = (pair[0], pair[1]);
                let stroke = if front {
                    Stroke::new(2.5_f32, color)
                } else {
                    Stroke::new(1.0_f32, color.gamma_multiply(0.35))
                };
                painter.line_segment([a, b], stroke);
            }
            let arrow = handle.arrow;
            if self.tool == ROTATE || arrow.length() <= 14.0 {
                continue;
            }
            let tip = self.center + arrow;
            let direction = arrow.normalized();
            let base = tip - direction * 11.0;
            painter.line_segment([self.center, base], Stroke::new(4.5_f32, halo));
            painter.line_segment([self.center, base], Stroke::new(2.5_f32, color));
            if self.tool == SCALE {
                let end = Rect::from_center_size(tip - direction * 5.0, vec2(10.0, 10.0));
                painter.rect(
                    end,
                    1.5,
                    color,
                    Stroke::new(0.85_f32, halo),
                    StrokeKind::Outside,
                );
            } else {
                let side = direction.rot90() * 4.0;
                painter.add(egui::Shape::convex_polygon(
                    vec![tip, base + side, base - side],
                    color,
                    Stroke::new(0.85_f32, halo),
                ));
            }
        }
        painter.circle(
            self.center,
            4.0,
            Color32::from_gray(32),
            Stroke::new(1.5_f32, Color32::WHITE),
        );
    }
}

/// Current change next to the pointer.
pub(super) fn value(painter: &Painter, rect: Rect, pos: Pos2, text: String) {
    let galley = painter.layout_no_wrap(text, FontId::proportional(13.0), Color32::WHITE);
    let size = galley.size() + vec2(16.0, 9.0);
    let place = Align2::LEFT_BOTTOM.anchor_size(pos + vec2(18.0, -14.0), size);
    let bounds = rect.shrink(6.0);
    let place = place.translate(vec2(
        (bounds.right() - place.right()).min(0.0),
        (bounds.top() - place.top()).max(0.0),
    ));
    painter.rect(
        place,
        6,
        Color32::from_rgba_unmultiplied(10, 20, 30, 225),
        Stroke::new(1.0_f32, Color32::from_white_alpha(50)),
        StrokeKind::Inside,
    );
    painter.galley(place.min + vec2(8.0, 4.5), galley, Color32::WHITE);
}

#[derive(Clone)]
pub(super) struct Drag {
    pub id: EntityUid,
    pub original: Transform,
    pub grip: Option<Grip>,
    tool: u8,
    snap: bool,
    reach: f32,
    from: Pos2,
    /// Grabbed point in the plane that the pointer moves in. Without one, the
    /// distance on screen decides.
    start: Option<Vec3>,
    normal: Vec3,
    /// Result to keep while the pointer is beyond the horizon of that plane.
    last: Option<(Transform, String)>,
}

impl Drag {
    pub(super) fn begin(
        id: EntityUid,
        original: Transform,
        gizmo: &Gizmo,
        snap: bool,
        (ray, from): (Ray, Pos2),
        grip: Option<Grip>,
        surface: Option<Vec3>,
    ) -> Option<Self> {
        let center = Vec3::from(original.translation);
        let (start, normal) = match (gizmo.tool, grip) {
            // The angle inside a circle seen almost from its edge would jump.
            (ROTATE, Some(g)) if ray.direction.dot(g.axis).abs() > 0.25 => {
                (ray.plane(center, g.axis), g.axis)
            }
            (ROTATE, _) | (SCALE, None) => (None, Vec3::Y),
            // A plane containing the axis and facing the camera avoids unstable scaling.
            (_, Some(g)) => {
                let normal = ray.direction - g.axis * ray.direction.dot(g.axis);
                let normal = normal.try_normalize()?;
                (Some(ray.plane(center, normal)?), normal)
            }
            // Drag the point actually picked, so tall objects stay under the pointer.
            (_, None) => (
                Some(ray.plane(surface.unwrap_or(center), Vec3::Y)?),
                Vec3::Y,
            ),
        };
        Some(Self {
            id,
            original,
            grip,
            tool: gizmo.tool,
            snap,
            reach: gizmo.reach,
            from,
            start,
            normal,
            last: None,
        })
    }

    /// New pose and its description for the current pointer.
    pub(super) fn follow(&mut self, ray: Ray, pos: Pos2) -> Option<(Transform, String)> {
        if let Some((t, text)) = self.moved(ray, pos)
            && t.validate().is_ok()
        {
            self.last = Some((t, text));
        }
        self.last.clone()
    }

    fn moved(&self, ray: Ray, pos: Pos2) -> Option<(Transform, String)> {
        let mut t = self.original;
        let pointer = pos - self.from;
        let name = self.grip.map_or("Y", |g| AXES[g.index].1);
        let round = |value: f32, step: f32| {
            if self.snap {
                (value / step).round() * step
            } else {
                value
            }
        };
        let offset = || Some(ray.plane(self.start?, self.normal)? - self.start?);
        let text = match (self.tool, self.grip) {
            (ROTATE, grip) => {
                let axis = grip.map_or(Vec3::Y, |g| g.axis);
                let angle = if let Some(start) = self.start {
                    let center = Vec3::from(t.translation);
                    let from = start - center;
                    let to = ray.plane(center, axis)? - center;
                    axis.dot(from.cross(to)).atan2(from.dot(to)).to_degrees()
                } else if let Some(g) = grip {
                    (pointer.dot(g.along) / g.along.length_sq().max(1.0)).to_degrees()
                } else {
                    pointer.x * 0.5
                };
                let angle = round(angle, TURN);
                let turn = Quat::from_axis_angle(axis, angle.to_radians());
                t.rotation = (turn * Quat::from_array(t.rotation)).normalize().to_array();
                // Adding zero turns a negative zero into a plain one.
                format!("{name} {:+.0}°", angle.round() + 0.0)
            }
            (SCALE, Some(g)) => {
                let grown = 1.0 + offset()?.dot(g.axis) / self.reach;
                let size = round(t.scale[g.index] * grown, STEP);
                let least = if self.snap { STEP } else { 0.001 };
                t.scale[g.index] = size.clamp(least, 1000.0);
                format!("{name} {:.2} m", t.scale[g.index])
            }
            (SCALE, None) => {
                let size = Vec3::from(t.scale);
                let largest = size.max_element();
                let grown = largest * ((pointer.x - pointer.y) / 100.0).exp2();
                let least = if self.snap { STEP } else { 0.001 };
                let factor = (round(grown, STEP).clamp(least, 1000.0) / largest)
                    .max(0.001 / size.min_element());
                t.scale = (size * factor).to_array();
                format!("×{factor:.2}")
            }
            (_, Some(g)) => {
                let amount = round(offset()?.dot(g.axis), STEP);
                t.translation = (Vec3::from(t.translation) + g.axis * amount).to_array();
                format!("{name} {:+.2} m", amount + 0.0)
            }
            (_, None) => {
                let offset = offset()?;
                let (x, z) = (round(offset.x, STEP), round(offset.z, STEP));
                t.translation[0] += x;
                t.translation[2] += z;
                format!("X {:+.2} m   Z {:+.2} m", x + 0.0, z + 0.0)
            }
        };
        Some((t, text))
    }
}

#[cfg(test)]
mod tests {
    use super::super::Camera;
    use super::*;
    use egui::pos2;

    const MOVE: u8 = 0;
    type Check = Result<(), &'static str>;

    fn cube() -> Transform {
        Transform {
            translation: Vec3::Y.to_array(),
            rotation: [0.0, 0.0, 0.0, 1.0],
            scale: [1.0; 3],
        }
    }

    struct Bench {
        camera: Camera,
        rect: Rect,
        snap: bool,
        local: bool,
        tool: u8,
        original: Transform,
    }
    impl Bench {
        fn new(tool: u8) -> Self {
            Self {
                camera: Camera::default(),
                rect: Rect::from_min_size(pos2(120.0, 40.0), vec2(900.0, 560.0)),
                snap: false,
                local: false,
                tool,
                original: cube(),
            }
        }
        fn gizmo(&self) -> Result<Gizmo, &'static str> {
            Gizmo::new(
                self.rect,
                self.camera.view_projection(self.rect.aspect_ratio()),
                self.camera.eye(),
                self.tool,
                &self.original,
                self.local,
            )
            .ok_or("no gizmo")
        }
        fn drag(
            &self,
            grip: Option<Grip>,
            from: Pos2,
            to: Pos2,
        ) -> Result<(Transform, String), &'static str> {
            let gizmo = self.gizmo()?;
            let press = (self.camera.ray(self.rect, from), from);
            let id = EntityUid::generate();
            let mut drag = Drag::begin(id, self.original, &gizmo, self.snap, press, grip, None)
                .ok_or("no drag")?;
            drag.follow(self.camera.ray(self.rect, to), to)
                .ok_or("no result")
        }
    }

    #[test]
    fn arrows_move_along_one_axis_in_steps_and_name_the_distance() -> Check {
        for snap in [false, true] {
            for turned in [false, true] {
                let mut bench = Bench::new(MOVE);
                bench.snap = snap;
                bench.local = turned;
                if turned {
                    bench.original.rotation = Quat::from_rotation_y(0.5).to_array();
                }
                let gizmo = bench.gizmo()?;
                for (index, handle) in gizmo.handles.iter().enumerate() {
                    let pos = gizmo.center + handle.arrow * 0.6;
                    let grip = gizmo.hit(pos).ok_or("missed the arrow")?;
                    assert_eq!((grip.index, grip.axis), (index, handle.axis));
                    let (t, text) = bench.drag(Some(grip), pos, pos + handle.arrow)?;
                    let offset = Vec3::from(t.translation) - Vec3::Y;
                    assert!(offset.dot(handle.axis) > 0.5, "{offset}");
                    assert!(offset.cross(handle.axis).length() < 1e-4);
                    assert_eq!((t.rotation, t.scale), (bench.original.rotation, [1.0; 3]));
                    let steps = offset.length() / STEP;
                    assert_eq!((steps - steps.round()).abs() < 1e-3, snap);
                    assert_eq!(text, format!("{} {:+.2} m", AXES[index].1, offset.length()));
                }
            }
        }
        Ok(())
    }

    #[test]
    fn rings_turn_the_object_with_the_pointer_and_snap_to_fifteen_degrees() -> Check {
        for snap in [false, true] {
            let mut bench = Bench::new(ROTATE);
            bench.snap = snap;
            let gizmo = bench.gizmo()?;
            for (index, handle) in gizmo.handles.iter().enumerate() {
                // Another ring can cross the same pixel, so look for a free place.
                let (n, from, grip) = handle
                    .ring
                    .iter()
                    .enumerate()
                    .filter_map(|(n, (p, _))| Some((n, *p, gizmo.hit(*p)?)))
                    .find(|(n, _, g)| g.index == index && *n + 9 < RING && handle.ring[n + 9].1)
                    .ok_or("missed the ring")?;
                // Nine of 72 segments are 45 degrees.
                let (t, text) = bench.drag(Some(grip), from, handle.ring[n + 9].0)?;
                let (axis, angle) = Quat::from_array(t.rotation).to_axis_angle();
                assert!(axis.dot(handle.axis) > 0.999, "{axis} {text}");
                assert!((angle.to_degrees() - 45.0).abs() < 1.0, "{angle}");
                assert_eq!(text, format!("{} +45°", AXES[index].1));
                assert_eq!((t.translation, t.scale), (cube().translation, [1.0; 3]));
                if snap {
                    assert!((angle.to_degrees() - 45.0).abs() < 0.01);
                }
            }
            // The object itself turns around the vertical axis.
            let center = gizmo.center;
            let (t, text) = bench.drag(None, center, center + vec2(62.0, 5.0))?;
            let expected = if snap { 30.0_f32 } else { 31.0 };
            let turn = Quat::from_rotation_y(expected.to_radians());
            assert!(Quat::from_array(t.rotation).dot(turn) > 0.99999);
            assert_eq!(text, format!("Y +{expected:.0}°"));
        }
        Ok(())
    }

    #[test]
    fn a_ring_seen_from_its_edge_follows_the_screen_without_jumping() -> Check {
        let mut bench = Bench::new(ROTATE);
        // Tilt the object so that its own Y ring points at the camera with its edge.
        let ahead = (bench.camera.eye() - Vec3::Y).normalize();
        let side = ahead.cross(Vec3::Y).normalize();
        bench.original.rotation = Quat::from_rotation_arc(Vec3::Y, side).to_array();
        bench.local = true;
        let gizmo = bench.gizmo()?;
        let from = gizmo.center;
        let grip = gizmo.hit(from).ok_or("missed the ring")?;
        assert_eq!(grip.index, 1);
        assert!(
            bench
                .camera
                .ray(bench.rect, from)
                .direction
                .dot(grip.axis)
                .abs()
                < 0.05
        );
        let mut previous = 0.0;
        for step in 1..=20 {
            let to = from + grip.along.normalized() * (step as f32 * 5.0);
            let (t, _) = bench.drag(Some(grip), from, to)?;
            let turn =
                Quat::from_array(t.rotation) * Quat::from_array(bench.original.rotation).inverse();
            let (axis, angle) = turn.to_axis_angle();
            let angle = angle * axis.dot(grip.axis).signum();
            assert!(
                (0.02..0.2).contains(&(angle - previous)),
                "{previous} {angle}"
            );
            previous = angle;
        }
        Ok(())
    }

    #[test]
    fn boxes_resize_one_side_and_the_object_resizes_as_a_whole() -> Check {
        let mut bench = Bench::new(SCALE);
        // Sizes follow the object even while the world axes are chosen.
        bench.original.rotation = Quat::from_rotation_y(0.6).to_array();
        bench.original.scale = [0.8, 2.0, 1.2];
        let gizmo = bench.gizmo()?;
        let own = Quat::from_array(bench.original.rotation) * Vec3::X;
        assert!((gizmo.handles[0].axis - own).length() < 1e-5);
        for snap in [false, true] {
            bench.snap = snap;
            for (index, handle) in gizmo.handles.iter().enumerate() {
                let pos = gizmo.center + handle.arrow * 0.7;
                let grip = gizmo.hit(pos).ok_or("missed the handle")?;
                let (t, text) = bench.drag(Some(grip), pos, pos + handle.arrow * 0.5)?;
                let grown = t.scale[index] / bench.original.scale[index];
                assert!((1.2..1.9).contains(&grown), "{text}");
                assert_eq!(text, format!("{} {:.2} m", AXES[index].1, t.scale[index]));
                if snap {
                    assert_eq!(t.scale[index] / STEP, (t.scale[index] / STEP).round());
                }
                for other in (0..3).filter(|i| *i != index) {
                    assert_eq!(t.scale[other], bench.original.scale[other]);
                }
                // Dragging far beyond the center stops at the smallest size.
                let (t, _) = bench.drag(Some(grip), pos, pos - handle.arrow * 9.0)?;
                assert_eq!(t.scale[index], if snap { STEP } else { 0.001 });
            }
        }
        bench.snap = false;
        let center = gizmo.center;
        let (t, text) = bench.drag(None, center, center + vec2(60.0, -40.0))?;
        assert_eq!((t.scale, text.as_str()), ([1.6, 4.0, 2.4], "×2.00"));
        bench.snap = true;
        let (t, text) = bench.drag(None, center, center + vec2(30.0, 2.0))?;
        assert!((t.scale[1] - 2.5).abs() < 1e-5 && text == "×1.25", "{text}");
        assert_eq!(t.translation, bench.original.translation);
        Ok(())
    }

    #[test]
    fn the_last_pose_stays_while_the_pointer_is_above_the_horizon() -> Check {
        let bench = Bench::new(MOVE);
        let gizmo = bench.gizmo()?;
        let from = gizmo.center;
        let press = (bench.camera.ray(bench.rect, from), from);
        let id = EntityUid::generate();
        let mut drag =
            Drag::begin(id, bench.original, &gizmo, false, press, None, None).ok_or("no drag")?;
        let to = from + vec2(30.0, 12.0);
        let kept = drag
            .follow(bench.camera.ray(bench.rect, to), to)
            .ok_or("no pose")?;
        assert!(
            kept.1.starts_with("X +") && kept.1.contains("   Z +"),
            "{}",
            kept.1
        );
        let sky = Ray {
            origin: bench.camera.eye(),
            direction: Vec3::Y,
        };
        assert_eq!(drag.follow(sky, pos2(5.0, 5.0)), Some(kept));
        Ok(())
    }
}
