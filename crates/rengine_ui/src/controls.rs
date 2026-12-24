//! Drawing primitives shared by editor chrome and the scene tree.

use egui::{
    Align2, Color32, FontId, Painter, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui, Vec2,
    pos2,
    text::{CCursor, CCursorRange},
    vec2,
};
use rengine_core::{SceneEntity, Shape};

pub(crate) use crate::locale::tr;
use crate::panels::Host;

// Kanat palette. Keep world axes and material swatches independent of UI accents.
pub(crate) const CYAN: Color32 = Color32::from_rgb(99, 229, 255);
pub(crate) const VIOLET: Color32 = Color32::from_rgb(184, 163, 255);
pub(crate) const PURPLE_FILL: Color32 = Color32::from_rgb(47, 42, 81);
pub(crate) const TEXT: Color32 = Color32::from_rgb(236, 242, 255);
pub(crate) const MID: Color32 = Color32::from_rgb(180, 193, 220);
pub(crate) const DIM: Color32 = Color32::from_rgb(141, 159, 192);
/// Errors and removals.
pub const RED: Color32 = Color32::from_rgb(255, 132, 150);
pub(crate) const PANEL: Color32 = Color32::from_rgb(19, 26, 43);
pub(crate) const HEADER: Color32 = Color32::from_rgb(14, 20, 35);
pub(crate) const INSET: Color32 = Color32::from_rgb(11, 17, 31);
pub(crate) const BORDER: Color32 = Color32::from_rgb(43, 57, 83);
pub(crate) const HOVER: Color32 = Color32::from_rgb(36, 50, 78);
pub(crate) const ACTIVE: Color32 = Color32::from_rgb(24, 61, 89);
pub(crate) const FIELD: Color32 = Color32::from_rgb(57, 74, 107);
/// Boxes to tick, round choices and the rail of a slider, three times as bright as the panel.
pub(crate) const MARK: Color32 = Color32::from_rgb(88, 108, 146);

/// Shared by custom-painted chrome and standard egui widgets. Keep semantic
/// accents identical so the editor's selection and axis colors remain familiar.
pub(crate) struct Theme {
    pub panel: Color32,
    pub header: Color32,
    pub inset: Color32,
    pub border: Color32,
    pub field: Color32,
    pub text: Color32,
    pub mid: Color32,
    pub dim: Color32,
}

impl Theme {
    pub(crate) const fn new(high_contrast: bool) -> Self {
        if high_contrast {
            Self {
                panel: Color32::from_rgb(5, 8, 14),
                header: Color32::BLACK,
                inset: Color32::BLACK,
                border: Color32::from_rgb(108, 129, 162),
                field: Color32::from_rgb(160, 180, 207),
                text: Color32::WHITE,
                mid: TEXT,
                dim: Color32::from_rgb(204, 216, 239),
            }
        } else {
            Self {
                panel: PANEL,
                header: HEADER,
                inset: INSET,
                border: BORDER,
                field: FIELD,
                text: TEXT,
                mid: MID,
                dim: DIM,
            }
        }
    }
}

pub(crate) fn theme() -> &'static Theme {
    const KANAT: Theme = Theme::new(false);
    const HIGH_CONTRAST: Theme = Theme::new(true);
    if crate::locale::high_contrast() {
        &HIGH_CONTRAST
    } else {
        &KANAT
    }
}

pub(crate) fn configure(ctx: &egui::Context, high_contrast: bool) {
    let theme = Theme::new(high_contrast);
    let mut v = egui::Visuals::dark();
    v.panel_fill = theme.panel;
    v.window_fill = theme.panel;
    v.weak_text_color = Some(theme.dim);
    v.hyperlink_color = CYAN;
    v.error_fg_color = RED;
    v.window_corner_radius = 12.into();
    v.menu_corner_radius = 8.into();
    v.text_cursor.stroke = Stroke::new(1.5_f32, CYAN);
    v.extreme_bg_color = theme.inset;
    v.faint_bg_color = theme.header;
    v.selection.bg_fill = ACTIVE;
    v.selection.stroke = Stroke::new(1.0_f32, CYAN);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, theme.text);
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, theme.border);
    v.window_stroke = Stroke::new(1.0_f32, theme.border);
    for (style, fill, fg) in [
        (&mut v.widgets.inactive, theme.header, theme.text),
        (&mut v.widgets.hovered, HOVER, theme.text),
        (&mut v.widgets.active, ACTIVE, CYAN),
        (&mut v.widgets.open, ACTIVE, CYAN),
    ] {
        style.bg_fill = fill;
        style.weak_bg_fill = fill;
        style.fg_stroke = Stroke::new(1.0_f32, fg);
        style.bg_stroke = Stroke::new(
            1.0_f32,
            if fill == HOVER {
                theme.field
            } else {
                theme.border
            },
        );
        style.corner_radius = 6.into();
        style.expansion = 0.;
    }
    // Buttons and menus paint the weak fill, so only these small controls change.
    v.widgets.inactive.bg_fill = if high_contrast { theme.border } else { MARK };
    ctx.set_visuals(v);
    ctx.style_mut(|s| {
        s.spacing.item_spacing = vec2(6., 6.);
        s.spacing.interact_size = vec2(32., 26.);
        s.spacing.button_padding = vec2(6., 5.);
        s.spacing.scroll.floating_width = 5.;
        s.text_styles
            .insert(egui::TextStyle::Body, FontId::proportional(14.));
        s.text_styles
            .insert(egui::TextStyle::Monospace, FontId::monospace(12.));
    });
}

/// Outlines for boxes to tick and round choices, so that they can be recognized while they are empty.
pub(crate) fn hollow<R>(ui: &mut Ui, corner: u8, add: impl FnOnce(&mut Ui) -> R) -> R {
    let before = ui.style().clone();
    let widgets = &mut ui.visuals_mut().widgets;
    widgets.inactive.bg_stroke.color = widgets.inactive.bg_fill;
    widgets.inactive.bg_fill = theme().inset;
    for style in [
        &mut widgets.inactive,
        &mut widgets.hovered,
        &mut widgets.active,
    ] {
        style.corner_radius = corner.into();
        style.fg_stroke.width = 2.;
    }
    let result = add(ui);
    ui.set_style(before);
    result
}

/// A box to tick.
pub(crate) fn tick<'a>(ui: &mut Ui, on: &'a mut bool, text: impl egui::IntoAtoms<'a>) -> Response {
    hollow(ui, 3, |ui| ui.checkbox(on, text))
}

/// One of several choices, only one of which is possible.
pub(crate) fn pick<'a, T: PartialEq>(
    ui: &mut Ui,
    now: &mut T,
    choice: T,
    text: impl egui::IntoAtoms<'a>,
) -> Response {
    hollow(ui, 7, |ui| ui.radio_value(now, choice, text))
}

pub(crate) fn type_name(shape: Shape) -> &'static str {
    match shape {
        Shape::Cube => tr("Cube", "Küp"),
        Shape::Mesh(_) => tr("Imported mesh", "İçe aktarılan model"),
        Shape::Sphere => tr("Sphere", "Küre"),
        Shape::Cylinder => tr("Cylinder", "Silindir"),
        Shape::Plane => tr("Plane", "Düzlem"),
        Shape::Cone => tr("Cone", "Koni"),
    }
}

pub(crate) fn srgb(colors: [f32; 3]) -> Color32 {
    let [r, g, b] = colors.map(|x| (255. * x).round() as u8);
    Color32::from_rgb(r, g, b)
}

pub(crate) fn label(p: &Painter, at: Pos2, value: &str, size: f32, color: Color32) {
    p.text(
        at,
        Align2::LEFT_CENTER,
        value,
        FontId::proportional(size),
        color,
    );
}

pub(crate) fn line(p: &Painter, r: Rect, y: f32) {
    p.hline(r.x_range(), y, Stroke::new(1.0_f32, theme().border));
}

pub(crate) fn row(ui: &mut Ui, h: f32) -> Rect {
    ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover())
        .0
}

pub(crate) fn click(ui: &Ui, r: Rect, id: impl std::hash::Hash) -> Response {
    ui.interact(r, ui.id().with(id), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Bring a control into sight that the Tab key reached outside the visible part of a page.
pub(crate) fn follow(hit: Response) -> Response {
    if hit.gained_focus() {
        hit.scroll_to_me(None);
    }
    hit
}

/// Ctrl (or Cmd) held for the click handled in this pass. The key can already be up again
/// when a slow frame delivers the whole click at once, so ask the button event as well.
pub fn command_click(ctx: &egui::Context) -> bool {
    ctx.input(|i| {
        i.modifiers.command
            || i.events.iter().any(|event| {
                matches!(event, egui::Event::PointerButton { button, modifiers, .. }
                    if *button == egui::PointerButton::Primary && modifiers.command)
            })
    })
}

/// Unsaved input of a menu. A menu that was closed starts again from the current values.
pub(crate) fn menu_draft<T: 'static + Clone + Send + Sync>(ui: &Ui, key: egui::Id) -> Option<T> {
    let pass = ui.ctx().cumulative_pass_nr();
    let (seen, draft) = ui.data_mut(|data| data.get_temp::<(u64, T)>(key))?;
    (pass.saturating_sub(seen) < 3).then_some(draft)
}
pub(crate) fn keep_menu_draft<T: 'static + Clone + Send + Sync>(ui: &Ui, key: egui::Id, draft: T) {
    let pass = ui.ctx().cumulative_pass_nr();
    ui.data_mut(|data| data.insert_temp(key, (pass, draft)));
}

/// Name field in a menu. The click that opens a submenu clears the focus again, so the field
/// takes it whenever no other widget has it. The old name is selected for typing over it.
pub(crate) fn name_field(ui: &mut Ui, name: &mut String) -> Response {
    let field = ui.text_edit_singleline(name);
    let idle = !field.has_focus() && !field.lost_focus();
    if idle && ui.memory(|memory| memory.focused().is_none()) {
        field.request_focus();
        let mut state = egui::TextEdit::load_state(ui.ctx(), field.id).unwrap_or_default();
        let all = CCursorRange::two(CCursor::new(0), CCursor::new(name.chars().count()));
        state.cursor.set_char_range(Some(all));
        state.store(ui.ctx(), field.id);
    }
    field
}

/// Fixed decimals without a sign on values that round to zero.
pub(crate) fn decimal(value: f64, places: usize) -> String {
    let text = format!("{value:.places$}");
    match text.strip_prefix('-') {
        Some(digits) if digits.bytes().all(|b| matches!(b, b'0' | b'.')) => digits.into(),
        _ => text,
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Icon {
    Home,
    Primitive(Shape),
    Host(Host),
    Layers,
    Grid,
    Play,
    Stop,
    Pen,
    Undo,
    Redo,
    Spark,
    Users,
    Eye,
    Search,
    Plus,
    Folder,
    File,
    Export,
    Check,
    Warning,
    Blocker,
    Later,
    Focus,
    Reset,
    Transform,
    Color,
    Trash,
    Tune,
    Close,
    Down,
    Right,
    Screen,
    Plug,
}

/// Symbol of an object in the scene tree and the inspector.
pub(crate) fn object_icon(object: &SceneEntity) -> Icon {
    Host::of(&object.components).map_or(Icon::Primitive(object.shape), Icon::Host)
}

pub(crate) fn icon(p: &Painter, center: Pos2, size: f32, symbol: Icon, color: Color32) {
    let s = size / 20.;
    let t = |x: f32, y: f32| center + s * vec2(x - 10., y - 10.);
    let stroke = Stroke::new((s * 1.6).max(1.2), color);
    let path = |a: &[(f32, f32)]| {
        p.line(a.iter().map(|&(x, y)| t(x, y)).collect(), stroke);
    };
    let segment = |a, b, c, d| {
        p.line_segment([t(a, b), t(c, d)], stroke);
    };
    let rect = |x, y, w, h| {
        p.rect_stroke(
            Rect::from_min_max(t(x, y), t(x + w, y + h)),
            2,
            stroke,
            StrokeKind::Middle,
        );
    };
    match symbol {
        Icon::Home => path(&[
            (2., 9.),
            (10., 2.),
            (18., 9.),
            (18., 18.),
            (12.5, 18.),
            (12.5, 12.),
            (7.5, 12.),
            (7.5, 18.),
            (2., 18.),
            (2., 9.),
        ]),
        Icon::Primitive(Shape::Cube | Shape::Mesh(_)) => {
            path(&[
                (10., 1.),
                (18., 5.5),
                (18., 14.5),
                (10., 19.),
                (2., 14.5),
                (2., 5.5),
                (10., 1.),
            ]);
            path(&[(2., 5.5), (10., 10.), (18., 5.5)]);
            segment(10., 10., 10., 19.);
        }
        Icon::Primitive(Shape::Sphere) => {
            p.circle_stroke(center, 8. * s, stroke);
            path(&[(2., 10.), (6., 12.), (14., 12.), (18., 10.)]);
            path(&[(10., 2.), (7., 7.), (7., 13.), (10., 18.)]);
        }
        Icon::Primitive(Shape::Cone) => path(&[
            (10., 2.),
            (18., 16.),
            (14., 18.),
            (6., 18.),
            (2., 16.),
            (10., 2.),
        ]),
        Icon::Primitive(Shape::Cylinder) => {
            path(&[
                (3., 5.),
                (5., 3.),
                (10., 2.),
                (15., 3.),
                (17., 5.),
                (15., 7.),
                (10., 8.),
                (5., 7.),
                (3., 5.),
                (3., 15.),
                (6., 17.),
                (10., 18.),
                (14., 17.),
                (17., 15.),
                (17., 5.),
            ]);
        }
        Icon::Host(Host::Empty) => {
            rect(2., 2., 10.5, 10.5);
            rect(7.5, 7.5, 10.5, 10.5);
        }
        Icon::Host(Host::Light) => {
            p.circle_stroke(center, 3.6 * s, stroke);
            for n in 0..8_u8 {
                let (y, x) = (f32::from(n) * std::f32::consts::FRAC_PI_4).sin_cos();
                segment(10. + 6. * x, 10. + 6. * y, 10. + 8.6 * x, 10. + 8.6 * y);
            }
        }
        Icon::Host(Host::Camera) => {
            rect(2., 5.5, 11., 9.);
            path(&[(13., 9.), (18., 6.), (18., 14.), (13., 11.)]);
        }
        Icon::Host(Host::Player) => {
            p.circle_stroke(t(10., 6.), 3.6 * s, stroke);
            path(&[
                (3., 18.),
                (4.5, 13.5),
                (8., 12.),
                (12., 12.),
                (15.5, 13.5),
                (17., 18.),
            ]);
        }
        Icon::Host(Host::Hud) => {
            rect(2., 3., 16., 14.);
            segment(6.5, 7., 13.5, 7.);
            segment(10., 7., 10., 13.5);
        }
        Icon::Primitive(Shape::Plane) | Icon::Layers => {
            let y = if matches!(symbol, Icon::Layers) {
                6.
            } else {
                10.
            };
            path(&[
                (10., y - 4.),
                (19., y),
                (10., y + 4.),
                (1., y),
                (10., y - 4.),
            ]);
            if y < 10. {
                for h in [10., 14.] {
                    path(&[(1., h), (10., h + 4.), (19., h)]);
                }
            }
        }
        Icon::Grid => {
            for x in [2., 11.] {
                for y in [2., 11.] {
                    rect(x, y, 6.5, 6.5);
                }
            }
        }
        Icon::Play => {
            p.add(egui::Shape::convex_polygon(
                vec![t(4., 2.), t(18., 10.), t(4., 18.)],
                color,
                Stroke::NONE,
            ));
        }
        Icon::Stop => {
            p.rect_filled(
                Rect::from_center_size(center, Vec2::splat(13. * s)),
                2,
                color,
            );
        }
        Icon::Undo | Icon::Redo => {
            let mirror = if matches!(symbol, Icon::Undo) {
                1.
            } else {
                -1.
            };
            let x = |v: f32| 10. + (v - 10.) * mirror;
            path(&[(x(8.), 2.), (x(3.), 7.), (x(8.), 12.)]);
            path(&[
                (x(3.), 7.),
                (x(13.), 7.),
                (x(16.), 8.),
                (x(18.), 11.),
                (x(18.), 16.),
            ]);
        }
        Icon::Pen => path(&[
            (3., 17.),
            (4., 12.),
            (14., 2.),
            (18., 6.),
            (8., 16.),
            (3., 17.),
        ]),
        Icon::Spark => {
            path(&[
                (8., 3.),
                (10., 9.),
                (16., 11.),
                (10., 13.),
                (8., 19.),
                (6., 13.),
                (0., 11.),
                (6., 9.),
                (8., 3.),
            ]);
            segment(16., 0., 16., 6.);
            segment(13., 3., 19., 3.);
        }
        Icon::Users => {
            p.circle_stroke(t(7., 6.), 3.2 * s, stroke);
            path(&[
                (1., 17.),
                (2., 14.),
                (5., 12.),
                (9., 12.),
                (12., 14.),
                (13., 17.),
            ]);
            path(&[(13., 3.), (15.5, 4.), (16., 7.), (14., 9.)]);
            path(&[(15., 12.), (18., 14.), (19., 17.)]);
        }
        Icon::Eye => {
            path(&[
                (1., 10.),
                (5., 5.5),
                (10., 4.),
                (15., 5.5),
                (19., 10.),
                (15., 14.5),
                (10., 16.),
                (5., 14.5),
                (1., 10.),
            ]);
            p.circle_filled(center, 2.8 * s, color);
        }
        Icon::Search => {
            p.circle_stroke(t(8., 8.), 5.7 * s, stroke);
            segment(12., 12., 18., 18.);
        }
        Icon::Plus => {
            segment(2., 10., 18., 10.);
            segment(10., 2., 10., 18.);
        }
        Icon::Folder => path(&[
            (2., 4.),
            (8., 4.),
            (10., 6.),
            (18., 6.),
            (18., 16.),
            (2., 16.),
            (2., 4.),
        ]),
        Icon::File => {
            path(&[
                (4., 2.),
                (12., 2.),
                (16., 6.),
                (16., 18.),
                (4., 18.),
                (4., 2.),
            ]);
            path(&[(12., 2.), (12., 6.), (16., 6.)]);
            segment(7., 10., 13., 10.);
            segment(7., 13., 11., 13.);
        }
        Icon::Export => {
            path(&[(3., 11.), (3., 18.), (17., 18.), (17., 11.)]);
            path(&[(6., 6.), (10., 2.), (14., 6.)]);
            segment(10., 2., 10., 13.);
        }
        Icon::Check => path(&[(3., 10.5), (8., 15.5), (17., 5.)]),
        Icon::Warning => {
            path(&[(10., 2.), (19., 18.), (1., 18.), (10., 2.)]);
            segment(10., 8., 10., 12.);
            p.circle_filled(t(10., 15.2), s.max(0.8), color);
        }
        Icon::Blocker => {
            p.circle_stroke(center, 8. * s, stroke);
            segment(7., 7., 13., 13.);
            segment(7., 13., 13., 7.);
        }
        Icon::Later => {
            p.circle_stroke(center, 5. * s, stroke);
        }
        Icon::Focus => {
            for x in [-1., 1.] {
                for y in [-1., 1.] {
                    path(&[
                        (10. + x * 8., 10. + y * 3.),
                        (10. + x * 8., 10. + y * 8.),
                        (10. + x * 3., 10. + y * 8.),
                    ]);
                }
            }
            p.circle_filled(center, 2. * s, color);
        }
        Icon::Reset => {
            path(&[(2., 4.), (2., 9.), (7., 9.)]);
            p.line(
                (0..20)
                    .map(|n| {
                        let a = 3.5 + n as f32 * 0.26;
                        t(10. + a.cos() * 7.5, 10. + a.sin() * 7.5)
                    })
                    .collect(),
                stroke,
            );
        }
        Icon::Transform => {
            segment(2., 10., 18., 10.);
            segment(10., 2., 10., 18.);
            for a in [-1., 1.] {
                path(&[(7., 10. + a * 5.), (10., 10. + a * 8.), (13., 10. + a * 5.)]);
                path(&[(10. + a * 5., 7.), (10. + a * 8., 10.), (10. + a * 5., 13.)]);
            }
        }
        Icon::Color => {
            p.circle_stroke(center, s * 8., stroke);
            p.circle_filled(t(7., 7.), 2. * s, color);
            segment(5., 16., 15., 4.);
        }
        Icon::Trash => {
            path(&[(4., 6.), (5., 18.), (15., 18.), (16., 6.)]);
            segment(2., 5., 18., 5.);
            segment(7., 2., 13., 2.);
            segment(8., 8., 8., 15.);
            segment(12., 8., 12., 15.);
        }
        Icon::Tune => {
            for (y, x) in [(4., 8.), (10., 14.), (16., 6.)] {
                segment(2., y, x - 2., y);
                segment(x + 2., y, 18., y);
                p.circle_stroke(t(x, y), 2. * s, stroke);
            }
        }
        Icon::Close => {
            segment(4., 4., 16., 16.);
            segment(4., 16., 16., 4.);
        }
        Icon::Down => path(&[(4., 7.), (10., 13.), (16., 7.)]),
        Icon::Right => path(&[(7., 4.), (13., 10.), (7., 16.)]),
        Icon::Screen => {
            rect(1.5, 3., 17., 11.);
            segment(10., 14., 10., 17.5);
            segment(6., 17.5, 14., 17.5);
        }
        Icon::Plug => {
            segment(7., 2., 7., 7.);
            segment(13., 2., 13., 7.);
            path(&[
                (3., 7.),
                (17., 7.),
                (17., 9.),
                (13., 14.),
                (7., 14.),
                (3., 9.),
                (3., 7.),
            ]);
            segment(10., 14., 10., 19.);
        }
    }
}

pub(crate) fn button(
    ui: &Ui,
    r: Rect,
    id: &str,
    symbol: Icon,
    title: &str,
    accent: bool,
) -> Response {
    let response = click(ui, r, id);
    let fill = match (accent, response.hovered() || response.has_focus()) {
        (true, false) => CYAN,
        (true, true) => Color32::from_rgb(157, 241, 255),
        (false, false) if matches!(symbol, Icon::Spark) => PURPLE_FILL,
        (false, false) => theme().panel,
        (false, true) => HOVER,
    };
    let color = match (accent, symbol) {
        (true, _) => theme().inset,
        (false, Icon::Trash) => RED,
        (false, _) => theme().text,
    };
    let p = ui.painter();
    p.rect(
        r,
        6,
        fill,
        (1., if accent { fill } else { theme().border }),
        StrokeKind::Inside,
    );
    button_label(p, r, symbol, title, color);
    response
}

pub(crate) fn button_label(p: &Painter, r: Rect, symbol: Icon, title: &str, color: Color32) {
    let center = if title.is_empty() {
        r.center()
    } else {
        let text = p.layout_no_wrap(title.into(), FontId::proportional(13.), color);
        let x = r.center().x - (text.size().x + 22.) / 2.;
        p.galley(
            pos2(x + 22., r.center().y - text.size().y / 2.),
            text,
            color,
        );
        pos2(x + 8., r.center().y)
    };
    let glyph = match symbol {
        Icon::Spark => VIOLET,
        Icon::Plus => CYAN,
        Icon::Stop => RED,
        _ => color,
    };
    icon(p, center, 16., symbol, glyph);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contrast_increases_for_labels_and_control_outlines() {
        let contrast = |fg: Color32, bg: Color32| {
            let luminance = |color: Color32| {
                let [r, g, b, _] = egui::Rgba::from(color).to_array();
                0.2126 * r + 0.7152 * g + 0.0722 * b
            };
            (luminance(fg) + 0.05) / (luminance(bg) + 0.05)
        };
        crate::locale::with_display(false, true, || {
            let t = theme();
            assert!(contrast(t.dim, t.panel) > contrast(DIM, PANEL));
            assert!(contrast(t.border, t.inset) >= 3.);
            assert!(contrast(t.text, t.panel) >= 7.);
        });
        assert_eq!(theme().panel, PANEL);
    }
}
