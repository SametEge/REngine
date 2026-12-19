//! Drawing primitives shared by editor chrome and the scene tree.

use egui::{
    Align2, Color32, FontId, Painter, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui, Vec2,
    pos2, vec2,
};
use rengine_core::Shape;

pub(crate) const MINT: Color32 = Color32::from_rgb(105, 230, 191);
pub(crate) const TEXT: Color32 = Color32::from_rgb(229, 233, 241);
pub(crate) const MID: Color32 = Color32::from_rgb(166, 177, 195);
pub(crate) const DIM: Color32 = Color32::from_rgb(136, 149, 169);
pub(crate) const RED: Color32 = Color32::from_rgb(255, 133, 139);
pub(crate) const PANEL: Color32 = Color32::from_rgb(26, 30, 38);
pub(crate) const HEADER: Color32 = Color32::from_rgb(22, 26, 33);
pub(crate) const INSET: Color32 = Color32::from_rgb(18, 22, 29);
pub(crate) const BORDER: Color32 = Color32::from_rgb(47, 54, 66);
pub(crate) const HOVER: Color32 = Color32::from_rgb(43, 50, 62);
pub(crate) const ACTIVE: Color32 = Color32::from_rgb(34, 67, 65);

pub(crate) fn configure(ctx: &egui::Context) {
    let mut v = egui::Visuals::dark();
    v.panel_fill = PANEL;
    v.window_fill = PANEL;
    v.extreme_bg_color = INSET;
    v.faint_bg_color = HEADER;
    v.selection.bg_fill = ACTIVE;
    v.selection.stroke = Stroke::new(1.0_f32, MINT);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT);
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER);
    v.window_stroke = Stroke::new(1.0_f32, BORDER);
    for (style, fill, fg) in [
        (&mut v.widgets.inactive, INSET, TEXT),
        (&mut v.widgets.hovered, HOVER, TEXT),
        (&mut v.widgets.active, ACTIVE, MINT),
        (&mut v.widgets.open, ACTIVE, MINT),
    ] {
        style.bg_fill = fill;
        style.weak_bg_fill = fill;
        style.fg_stroke = Stroke::new(1.0_f32, fg);
        style.bg_stroke = Stroke::new(1.0_f32, BORDER);
        style.corner_radius = 5.into();
        style.expansion = 0.;
    }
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

pub(crate) fn type_name(shape: Shape) -> &'static str {
    match shape {
        Shape::Cube => "Cube",
        Shape::Mesh(_) => "Imported mesh",
        Shape::Sphere => "Sphere",
        Shape::Cylinder => "Cylinder",
        Shape::Plane => "Plane",
        Shape::Cone => "Cone",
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
    p.hline(r.x_range(), y, Stroke::new(1.0_f32, BORDER));
}

pub(crate) fn row(ui: &mut Ui, h: f32) -> Rect {
    ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover())
        .0
}

pub(crate) fn click(ui: &Ui, r: Rect, id: impl std::hash::Hash) -> Response {
    ui.interact(r, ui.id().with(id), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand)
}

#[derive(Clone, Copy)]
pub(crate) enum Icon {
    Primitive(Shape),
    Layers,
    Grid,
    Play,
    Stop,
    Pen,
    Spark,
    Users,
    Search,
    Plus,
    Folder,
    File,
    Focus,
    Reset,
    Transform,
    Color,
    Trash,
    Tune,
    Close,
    Down,
    Right,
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
        (true, false) => MINT,
        (true, true) => Color32::from_rgb(143, 248, 212),
        (false, false) => PANEL,
        (false, true) => HOVER,
    };
    let color = if accent { INSET } else { TEXT };
    let p = ui.painter();
    p.rect(
        r,
        6,
        fill,
        (1., if accent { fill } else { BORDER }),
        StrokeKind::Inside,
    );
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
    icon(p, center, 16., symbol, color);
    response
}
