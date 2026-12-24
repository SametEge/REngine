//! Measured numbers and the question about a new card, both on top of the 3D view.

use egui::{
    Align2, Area, Context, FontId, Frame, Margin, Order, Painter, Rect, StrokeKind, pos2, vec2,
};

use super::*;
use crate::controls::*;

/// Side of the corner in which the axes of the scene turn.
const AXES: f32 = 100.;

/// Draw the numbers beside the axes in the upper right corner of the viewport `r`.
///
/// `tools` is the width of the toolbar on the left. The numbers move below the axes where all
/// three do not fit side by side.
pub(crate) fn overlay(p: &Painter, r: Rect, tools: f32, view: &View) {
    if !view.settings.overlay {
        return;
    }
    let numbers = view.numbers.as_ref().filter(|numbers| numbers.frames > 0);
    let first = numbers.map_or_else(
        || tr("Measuring…", "Ölçülüyor…").to_owned(),
        |n| format!("{:.0} FPS   {} ms", n.fps, decimal(f64::from(n.frame), 1)),
    );
    let work = numbers.and_then(|numbers| numbers.work).map_or_else(
        || "—".to_owned(),
        |work| format!("{} ms", decimal(f64::from(work.total()), 2)),
    );
    let memory = view.memory.and_then(|memory| memory.used);
    let memory = memory.map_or_else(|| "—".to_owned(), page::bytes);
    let scene = tr("Scene (GPU)", "Sahne (GPU)");
    let second = format!("{scene} {work}   VRAM {memory}");
    let first = p.layout_no_wrap(first, FontId::proportional(14.), theme().text);
    let second = p.layout_no_wrap(second, FontId::proportional(12.), theme().mid);
    let size = vec2(first.size().x.max(second.size().x) + 20., 42.);
    let beside = r.width() - tools >= size.x + AXES + 12.;
    let corner = if beside {
        r.right_top() + vec2(-AXES, 12.)
    } else {
        r.right_top() + vec2(-12., AXES)
    };
    let place = Rect::from_min_size(corner - vec2(size.x, 0.), size);
    p.rect(
        place,
        8,
        theme().header,
        (1., theme().field),
        StrokeKind::Inside,
    );
    for (text, y) in [(first, 13.), (second, 29.)] {
        let at = pos2(place.right() - 10., place.top() + y);
        let line = Align2::RIGHT_CENTER.anchor_size(at, text.size());
        p.galley(line.min, text, theme().text);
    }
}

impl State {
    /// Keep the question about a new device in sight after the settings were closed.
    pub(crate) fn ask(&mut self, ctx: &Context, r: Rect, view: &View) {
        if view.trial.is_none() {
            return;
        }
        let width = (r.width() - 24.).clamp(200., 400.);
        Area::new("graphics-trial".into())
            .order(Order::Foreground)
            .fixed_pos(pos2(r.center().x - width / 2., r.top() + 100.))
            .show(ctx, |ui| {
                Frame::new()
                    .inner_margin(Margin::ZERO)
                    .fill(theme().panel)
                    .corner_radius(9)
                    .show(ui, |ui| {
                        ui.set_width(width);
                        self.trial(ui, view);
                    });
            });
    }
}
