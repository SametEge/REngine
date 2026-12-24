//! Other people in the scene: what they select, move, look at and propose. The shapes are
//! part of the panels, so they never change the picture of the game itself.

use egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, pos2, vec2};
use glam::{Mat4, Quat, Vec3};
use rengine_game::NEAR;
use rengine_ui::{MARKER, room};

use super::{motion::PULSE, *};
use crate::interaction::HANDLE;

/// Projection of one frame.
struct Lens {
    rect: Rect,
    matrix: Mat4,
}

fn corner(t: &Transform, index: usize) -> Vec3 {
    let sign = |bit| if index & bit == 0 { -0.5 } else { 0.5 };
    let corner = Vec3::new(sign(1), sign(2), sign(4)) * Vec3::from(t.scale);
    Vec3::from(t.translation) + Quat::from_array(t.rotation) * corner
}

impl Lens {
    /// Place on the screen. None for points behind the camera.
    fn point(&self, point: Vec3) -> Option<Pos2> {
        let clip = self.matrix * point.extend(1.);
        let half = self.rect.size() * (0.5 / clip.w);
        (clip.w > NEAR).then(|| self.rect.center() + vec2(clip.x * half.x, -clip.y * half.y))
    }

    /// Edges of the box around an object.
    fn edges(&self, t: &Transform) -> Vec<[Pos2; 2]> {
        let points: [Option<Pos2>; 8] = std::array::from_fn(|i| self.point(corner(t, i)));
        let mut edges = vec![];
        for (i, point) in points.iter().enumerate() {
            for bit in [1, 2, 4] {
                if i & bit == 0
                    && let (Some(a), Some(b)) = (point, points[i | bit])
                {
                    edges.push([*a, b]);
                }
            }
        }
        edges
    }

    /// Middle of the upper edge of an object on the screen, if a part of it is visible.
    fn top(&self, t: &Transform) -> Option<Pos2> {
        let points = (0..8).filter_map(|i| self.point(corner(t, i)));
        let mut area = Rect::NOTHING;
        for point in points {
            area.extend_with(point);
        }
        let seen = area.intersect(self.rect);
        seen.is_positive().then(|| seen.center_top())
    }
}

/// How an object is marked.
#[derive(Clone, Copy)]
enum Line {
    Solid(f32),
    Dashed,
}

struct Artist<'a> {
    painter: &'a Painter,
    lens: Lens,
    /// Labels that are placed already.
    labels: Vec<Rect>,
}

impl Artist<'_> {
    fn mark(&self, t: &Transform, symbol: bool, color: Color32, line: Line) {
        if symbol {
            if let Some(center) = self.lens.point(t.translation.into()) {
                let stroke = Stroke::new(2_f32, color);
                self.painter.circle_stroke(center, MARKER + 4., stroke);
            }
            return;
        }
        for edge in self.lens.edges(t) {
            match line {
                Line::Solid(width) => {
                    self.painter.line_segment(edge, (width, color));
                }
                Line::Dashed => {
                    let stroke = Stroke::new(1.6_f32, color);
                    self.painter
                        .extend(Shape::dashed_line(&edge, stroke, 6., 4.));
                }
            }
        }
    }

    /// Label above a point. It moves up while it would cover another one.
    fn tag(&mut self, at: Pos2, text: &str, color: Color32) {
        let size = room::tag_size(self.painter, text);
        let bounds = self.lens.rect.shrink(4.);
        let mut area = Rect::from_center_size(at - vec2(0., size.y * 0.5 + 6.), size);
        for _ in 0..8 {
            let Some(other) = self.labels.iter().find(|other| other.intersects(area)) else {
                break;
            };
            area = area.translate(vec2(0., other.top() - area.bottom() - 3.));
        }
        let inside =
            |low: f32, high: f32, min: f32, max: f32| (min - low).max(0.) + (max - high).min(0.);
        area = area.translate(vec2(
            inside(area.left(), area.right(), bounds.left(), bounds.right()),
            inside(area.top(), area.bottom(), bounds.top(), bounds.bottom()),
        ));
        room::tag(self.painter, area, text, color);
        self.labels.push(area);
    }

    /// Pointer of someone on a surface.
    fn cursor(&self, at: Pos2, color: Color32) {
        let points = [(0., 0.), (0., 16.), (4.2, 12.2), (11.4, 11.4)];
        let points = points.map(|(x, y)| at + vec2(x, y)).to_vec();
        let edge = Stroke::new(1_f32, Color32::from_black_alpha(170));
        self.painter.add(Shape::convex_polygon(points, color, edge));
    }

    /// Place from which someone looks.
    fn eye(&self, at: Pos2, toward: Option<Pos2>, color: Color32) {
        if let Some(toward) = toward {
            let way = (toward - at).normalized() * 17.;
            self.painter
                .line_segment([at, at + way], (2., color.gamma_multiply(0.7)));
        }
        self.painter
            .circle_filled(at, 7.5, Color32::from_black_alpha(150));
        self.painter.circle_stroke(at, 7.5, (1.6, color));
        self.painter.circle_filled(at, 3., color);
    }
}

impl EditorSession {
    /// Draw the others above the scene image. `pointer` is the own position for them.
    pub(crate) fn draw_room(&mut self, painter: &Painter, rect: Rect, pointer: Option<Pos2>) {
        self.room.pointer = pointer
            .filter(|pos| rect.contains(*pos))
            .map(|pos| (rect, pos));
        if self.play.is_some() || !rect.is_positive() {
            return;
        }
        let Some(visit) = self.room.entered() else {
            return;
        };
        let turkish = self.turkish();
        let project = &self.project;
        let scene = project.active_scene();
        let poses = self.room.poses(project);
        let object = |id: EntityUid| {
            let data = project.entities().get(&id)?;
            let pose = poses.get(&id).copied().unwrap_or(data.transform);
            (!data.components.hidden).then(|| (pose, data.components.marker()))
        };
        let seat = &visit.seat;
        let tint = |who: Uuid| seat.person(who).map(|p| room::color(p.color));
        let mut artist = Artist {
            painter,
            lens: Lens {
                rect,
                matrix: self.camera.view_projection(rect.aspect_ratio()),
            },
            labels: vec![],
        };
        // Everybody may select the same object. The own handle stays in sight and in reach.
        let own = self.selected.filter(|_| self.studio.preview().is_none());
        if let Some(center) = own
            .and_then(object)
            .and_then(|(pose, _)| artist.lens.point(pose.translation.into()))
        {
            let handle = Rect::from_min_max(center - HANDLE, center + vec2(HANDLE.x, 0.));
            artist.labels.push(handle);
        }

        for (id, pulse) in &visit.motion.pulses {
            let Some(color) = tint(pulse.by) else {
                continue;
            };
            let gone = pulse.place.map(|place| (place, false));
            let Some((mut pose, symbol)) = gone.or_else(|| object(*id)) else {
                continue;
            };
            let share = 1. - pulse.age / PULSE;
            let grow = 1. + 0.12 * share * share;
            pose.scale = pose.scale.map(|side| side * grow);
            let line = Line::Solid(1.5 + 1.5 * share);
            artist.mark(&pose, symbol, color.gamma_multiply(share), line);
        }

        for (&who, changes) in seat.previews() {
            let Some(person) = seat.person(who) else {
                continue;
            };
            let color = room::color(person.color);
            let mut top: Option<Pos2> = None;
            for change in changes {
                let Change::Object {
                    scene: place,
                    before,
                    after,
                    ..
                } = change
                else {
                    continue;
                };
                let Some(data) = after.as_deref().or(before.as_deref()) else {
                    continue;
                };
                if place != scene || data.components.hidden {
                    continue;
                }
                let color = if after.is_some() {
                    color
                } else {
                    rengine_ui::DANGER
                };
                let symbol = data.components.marker();
                artist.mark(&data.transform, symbol, color, Line::Dashed);
                let edge = artist.lens.top(&data.transform);
                top = match (top, edge) {
                    (Some(a), Some(b)) => Some(if b.y < a.y { b } else { a }),
                    (a, b) => a.or(b),
                };
            }
            if let Some(top) = top {
                let text = room::proposal(&person.name, changes.len(), turkish);
                artist.tag(top, &text, color);
            }
        }

        let own = self.camera.view.eye();
        for (who, seen) in seat.seen() {
            let (Some(person), Some(shown)) = (seat.person(*who), visit.motion.person(*who)) else {
                continue;
            };
            let seen = &seen.presence;
            if seen.scene != scene {
                continue;
            }
            let color = room::color(person.color);
            let moving = seen.moving.iter().map(|(id, _)| *id);
            let mut place = None;
            for id in seen.selection.iter().copied().chain(moving) {
                let Some((pose, symbol)) = object(id) else {
                    continue;
                };
                artist.mark(&pose, symbol, color, Line::Solid(2.));
                if place.is_none() {
                    place = artist.lens.top(&pose);
                }
            }
            let cursor = shown.cursor.and_then(|point| artist.lens.point(point));
            let cursor = cursor.filter(|at| rect.contains(*at));
            if let Some(at) = cursor {
                artist.cursor(at, color);
            }
            // Someone who looks through the same eyes would only cover the scene.
            let apart = shown.eye.distance(own) > 1.2 && visit.follow != Some(*who);
            let eye = artist.lens.point(shown.eye).filter(|_| apart);
            let eye = eye.filter(|at| rect.contains(*at));
            if let Some(at) = eye {
                artist.eye(at, artist.lens.point(shown.target), color);
            }
            let below = vec2(0., 34.);
            let at = place.or(cursor.map(|at| at + below)).or(eye.map(above));
            if let Some(at) = at {
                let subject = seen.subject.as_deref();
                let text = room::label(&person.name, seen.activity, subject, turkish);
                artist.tag(at, &text, color);
            }
        }
    }

    /// Objects of a proposal that this person wants to see in full, in the color of its owner.
    pub(crate) fn ghosts(&self) -> Vec<SceneEntity> {
        let Some(visit) = self.room.entered() else {
            return vec![];
        };
        let Some(changes) = visit.peek.and_then(|who| visit.seat.previews().get(&who)) else {
            return vec![];
        };
        let scene = self.project.active_scene();
        let visible = |change: &Change| match change {
            Change::Object {
                scene: place,
                after: Some(after),
                ..
            } if place == scene => Some((**after).clone()),
            _ => None,
        };
        let objects = changes.iter().filter_map(visible);
        objects
            .filter(|d| !d.components.hidden && !d.components.marker())
            .collect()
    }
}

fn above(at: Pos2) -> Pos2 {
    pos2(at.x, at.y - 9.)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_box_is_outlined_only_in_front_of_the_camera() {
        let camera = Eye::default();
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(800., 500.));
        let lens = Lens {
            rect,
            matrix: camera.view_projection(rect.aspect_ratio()),
        };
        let mut t = Transform {
            translation: camera.pivot.to_array(),
            rotation: [0., 0., 0., 1.],
            scale: [1.; 3],
        };
        assert_eq!(lens.edges(&t).len(), 12);
        let top = lens.top(&t);
        assert!(top.is_some_and(|top| top.y < rect.center().y && rect.contains(top)));
        let behind = camera.eye() + (camera.eye() - camera.pivot);
        t.translation = behind.to_array();
        assert!(lens.edges(&t).is_empty() && lens.top(&t).is_none());
    }
}
