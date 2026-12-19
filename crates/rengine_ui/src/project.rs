//! Scene explorer and the virtual project file browser.

use std::collections::BTreeMap;

use egui::{
    Align2, FontId, Popup, Rect, ScrollArea, StrokeKind, TextEdit, Ui, UiBuilder, pos2, vec2,
};
use rengine_core::{EntityUid, SceneEntity, Shape};

use crate::{
    controls::*,
    panels::{Action, Dialog, PanelModel, Panels},
};

#[derive(Default)]
struct Folder<'a> {
    children: BTreeMap<&'a str, Folder<'a>>,
    files: Vec<(&'a str, EntityUid, &'a SceneEntity)>,
    count: usize,
    selected: bool,
}

impl<'a> Folder<'a> {
    fn add(&mut self, name: &'a str, id: EntityUid, item: &'a SceneEntity, selected: bool) {
        self.count += 1;
        self.selected |= selected;
        if let Some((group, rest)) = name.split_once(" / ") {
            self.children
                .entry(group)
                .or_default()
                .add(rest, id, item, selected);
        } else {
            self.files.push((name, id, item));
        }
    }

    fn draw(
        &mut self,
        ui: &mut Ui,
        path: &str,
        panels: &mut Panels,
        model: &PanelModel<'_>,
        out: &mut Vec<Action>,
    ) {
        let depth = path.matches('/').count() as f32;
        let indent = depth * 15.;
        let reveal = panels.previous != model.selected;
        self.files
            .sort_unstable_by_key(|(name, id, _)| (*name, *id));
        for &(name, id, entity) in &self.files {
            let rect = row(ui, 28.);
            let selected = model.selected == Some(id);
            let response = click(ui, rect, id);
            if selected && reveal {
                response.scroll_to_me(None);
            }
            if !model.read_only() && response.clicked() {
                out.push(Action::Select(Some(id)));
            }
            if response.double_clicked() {
                out.push(Action::Focus(id));
            }
            if !ui.is_rect_visible(rect) {
                continue;
            }
            let p = ui.painter();
            if selected || response.hovered() {
                p.rect_filled(
                    rect.shrink2(vec2(0., 1.)),
                    5,
                    if selected { ACTIVE } else { HOVER },
                );
            }
            let center = rect.left_center() + vec2(21. + indent, 0.);
            if depth > 0. {
                p.vline(
                    center.x - 20.,
                    rect.y_range(),
                    (1., if selected { MINT } else { BORDER }),
                );
            }
            icon(
                p,
                center,
                15.,
                Icon::Primitive(entity.shape),
                if selected { MINT } else { MID },
            );
            let clipped = p.with_clip_rect(rect.shrink2(vec2(20., 0.)));
            label(
                &clipped,
                center + vec2(15., 0.),
                name,
                13.,
                if selected { MINT } else { TEXT },
            );
            p.circle_filled(rect.right_center() - vec2(12., 0.), 4., srgb(entity.color));
            response.on_hover_text(&entity.name);
        }
        for (name, folder) in &mut self.children {
            let key = format!("{path}/{name}");
            if reveal && folder.selected {
                panels.expanded.insert(key.clone());
            }
            let searching = !panels.filter.trim().is_empty();
            let rect = row(ui, 29.);
            let mut open = searching || panels.expanded.contains(&key);
            if !searching {
                let response = click(ui, rect, &key);
                if response.hovered() {
                    ui.painter().rect_filled(rect, 5, HOVER);
                }
                if response.clicked() {
                    open = !open;
                    if open {
                        panels.expanded.insert(key.clone());
                    } else {
                        panels.expanded.remove(&key);
                    }
                }
            }
            let center = rect.left_center() + vec2(indent + 9., 0.);
            let p = ui.painter();
            icon(
                p,
                center,
                13.,
                if open { Icon::Down } else { Icon::Right },
                DIM,
            );
            icon(p, center + vec2(19., 0.), 16., Icon::Folder, MID);
            label(p, center + vec2(34., 0.), name, 13.5, TEXT);
            p.text(
                rect.right_center() - vec2(7., 0.),
                Align2::RIGHT_CENTER,
                folder.count.to_string(),
                FontId::monospace(11.),
                DIM,
            );
            if open {
                folder.draw(ui, &key, panels, model, out);
            }
        }
    }
}

pub(crate) fn show(
    ui: &mut Ui,
    panels: &mut Panels,
    model: &PanelModel<'_>,
    out: &mut Vec<Action>,
) {
    let r = ui.max_rect();
    let p = ui.painter().clone();
    let header = row(ui, 48.);
    let c = header.left_center() + vec2(21., 0.);
    icon(&p, c, 17., Icon::Layers, MID);
    label(&p, c + vec2(17., 0.), "Scene", 15., TEXT);
    label(
        &p,
        c + vec2(64., 0.),
        &model.project.entities().len().to_string(),
        12.,
        DIM,
    );
    if !model.read_only() {
        let add = Rect::from_center_size(header.right_center() - vec2(27., 0.), vec2(29., 26.));
        let resp = button(ui, add, "add", Icon::Plus, "", false).on_hover_text("Add primitive");
        Popup::menu(&resp).show(|ui| primitive_menu(ui, out));
    }
    let search = row(ui, 30.).shrink2(vec2(12., 0.));
    p.rect(search, 6, INSET, (1., BORDER), StrokeKind::Inside);
    icon(
        &p,
        search.left_center() + vec2(14., 0.),
        14.,
        Icon::Search,
        DIM,
    );
    let input = Rect::from_min_max(search.min + vec2(25., 0.), search.max - vec2(22., 0.));
    ui.place(
        input,
        TextEdit::singleline(&mut panels.filter)
            .frame(false)
            .hint_text("Filter objects")
            .font(FontId::proportional(13.)),
    );
    if !panels.filter.is_empty() {
        let clear = Rect::from_center_size(search.right_center() - vec2(13., 0.), vec2(21., 20.));
        icon(&p, clear.center(), 13., Icon::Close, MID);
        if click(ui, clear, "clear").clicked() {
            panels.filter.clear();
        }
    }
    let filter = panels.filter.trim().to_lowercase();
    let mut tree = Folder::default();
    for (&id, item) in model.project.entities() {
        if filter.is_empty() || item.name.to_lowercase().contains(&filter) {
            tree.add(&item.name, id, item, Some(id) == model.selected);
        }
    }
    let split = r.bottom() - 149.;
    let tree_rect = Rect::from_min_max(
        search.left_bottom() + vec2(-4., 9.),
        pos2(r.right() - 8., split - 8.),
    );
    let mut branch = ui.new_child(UiBuilder::new().max_rect(tree_rect).id_salt("objects"));
    ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(&mut branch, |ui| {
            if tree.count == 0 {
                ui.weak(if filter.is_empty() {
                    "Add a primitive to start."
                } else {
                    "No matches"
                });
            }
            tree.draw(ui, "", panels, model, out);
        });
    line(&p, r, split);
    let left = pos2(r.left() + 21., split + 23.);
    icon(&p, left, 17., Icon::Folder, MID);
    label(&p, left + vec2(17., 0.), "Project Files", 15., TEXT);
    let folder = left + vec2(0., 35.);
    icon(&p, folder, 16., Icon::Folder, MINT);
    label(&p, folder + vec2(16., 0.), "Pine Ridge", 13.5, TEXT);
    p.text(
        pos2(r.right() - 15., folder.y),
        Align2::RIGHT_CENTER,
        "Local",
        FontId::proportional(12.),
        DIM,
    );
    p.vline(folder.x, folder.y + 13.0..=folder.y + 60.0, (1., BORDER));
    for (i, title, glyph) in [
        (0., "scene.json", Icon::File),
        (1., "Primitives", Icon::Grid),
    ] {
        let rect = Rect::from_min_size(
            pos2(folder.x + 7., folder.y + 16. + i * 30.),
            vec2(r.width() - 36., 29.),
        );
        let response = click(ui, rect, title);
        if response.hovered() {
            p.rect_filled(rect, 4, HOVER);
        }
        let center = rect.left_center() + vec2(13., 0.);
        icon(&p, center, 15., glyph, MID);
        label(&p, center + vec2(14., 0.), title, 13., MID);
        if title == "Primitives" {
            Popup::menu(&response).show(|ui| {
                if model.read_only() {
                    ui.label("Stop the playtest to add objects.");
                } else {
                    primitive_menu(ui, out);
                }
            });
        } else if response.clicked() {
            panels.preview = match serde_json::to_string_pretty(model.project) {
                Ok(json) => json,
                Err(error) => format!("Could not prepare a preview. {error}"),
            };
            panels.dialog = Some(Dialog::Snapshot);
        }
    }
}

fn primitive_menu(ui: &mut Ui, out: &mut Vec<Action>) {
    ui.set_width(148.);
    ui.weak("Add primitive");
    for shape in [
        Shape::Cube,
        Shape::Sphere,
        Shape::Cylinder,
        Shape::Cone,
        Shape::Plane,
    ] {
        let r = row(ui, 28.);
        let resp = click(ui, r, type_name(shape));
        if resp.hovered() {
            ui.painter().rect_filled(r, 5, HOVER);
        }
        let c = r.left_center() + vec2(14., 0.);
        icon(ui.painter(), c, 16., Icon::Primitive(shape), MINT);
        label(
            ui.painter(),
            c + vec2(16., 0.),
            type_name(shape),
            13.5,
            TEXT,
        );
        if resp.clicked() {
            out.push(Action::Spawn(shape));
            ui.close();
        }
    }
}
