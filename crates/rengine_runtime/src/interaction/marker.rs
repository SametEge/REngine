//! Viewport symbols of objects that have a place in the scene but no shape of their own.

use std::collections::BTreeMap;

use egui::{Painter, Pos2, Rect, Vec2};
use glam::{Mat4, Vec3};
use rengine_core::{EntityUid, ProjectSnapshot, Transform};
use rengine_game::NEAR;
use rengine_ui::{Host, MARKER};

struct Marker {
    id: EntityUid,
    host: Host,
    pose: Transform,
    center: Pos2,
    depth: f32,
}

/// Symbols in view, the farthest first. `poses` holds objects that a running drag moves.
fn visible(
    rect: Rect,
    matrix: Mat4,
    project: &ProjectSnapshot,
    poses: &BTreeMap<EntityUid, Transform>,
) -> Vec<Marker> {
    let mut markers: Vec<_> = project
        .entities()
        .iter()
        .filter(|(_, data)| !data.components.hidden)
        .filter_map(|(&id, data)| {
            let host = Host::of(&data.components)?;
            let pose = *poses.get(&id).unwrap_or(&data.transform);
            let clip = matrix * Vec3::from(pose.translation).extend(1.0);
            let half = rect.size() * (0.5 / clip.w);
            let center = rect.center() + Vec2::new(clip.x * half.x, -clip.y * half.y);
            (clip.w > NEAR && rect.contains(center)).then_some(Marker {
                id,
                host,
                pose,
                center,
                depth: clip.w,
            })
        })
        .collect();
    markers.sort_by(|a, b| b.depth.total_cmp(&a.depth));
    markers
}

/// Symbol below the pointer. The nearest object wins, exactly as it is drawn.
pub(super) fn pick(
    rect: Rect,
    matrix: Mat4,
    project: &ProjectSnapshot,
    pos: Pos2,
) -> Option<(EntityUid, Transform)> {
    visible(rect, matrix, project, &BTreeMap::new())
        .into_iter()
        .rfind(|marker| marker.center.distance(pos) <= MARKER)
        .map(|marker| (marker.id, marker.pose))
}

pub(super) fn draw(
    painter: &Painter,
    rect: Rect,
    matrix: Mat4,
    project: &ProjectSnapshot,
    poses: &BTreeMap<EntityUid, Transform>,
    chosen: impl Fn(EntityUid) -> bool,
) {
    for marker in visible(rect, matrix, project, poses) {
        rengine_ui::marker(painter, marker.center, marker.host, chosen(marker.id));
    }
}
