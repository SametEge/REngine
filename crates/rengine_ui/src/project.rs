//! Scene explorer and the virtual project file browser.

use std::collections::BTreeMap;

use egui::{
    Align2, Button, FontId, Key, Popup, PopupCloseBehavior, Rect, ScrollArea, StrokeKind, TextEdit,
    Ui, UiBuilder, WidgetInfo, WidgetType, pos2, vec2,
};
use rengine_core::{EntityUid, SceneEntity, Shape};

use crate::{
    controls::*,
    panels::{Action, Dialog, Host, PanelModel, Panels},
};

#[derive(Default)]
struct Folder<'a> {
    children: BTreeMap<&'a str, Folder<'a>>,
    files: Vec<(&'a str, EntityUid, &'a SceneEntity)>,
    nodes: BTreeMap<EntityUid, Folder<'a>>,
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
        let indent = (depth * 15.).min(ui.available_width() * 0.5);
        let reveal = panels.previous != model.selected;
        self.files
            .sort_unstable_by_key(|(name, id, _)| (*name, *id));
        for &(name, id, entity) in &self.files {
            let rect = row(ui, 28.);
            let selected = model.selected == Some(id) || model.home.extra.contains(&id);
            let response = click(ui, rect, id);
            if selected && reveal {
                response.scroll_to_me(None);
            }
            if response.clicked() && command_click(ui.ctx()) {
                out.push(Action::Toggle(id));
            } else if response.clicked() {
                out.push(Action::Select(Some(id)));
            } else if response.secondary_clicked() && model.selected != Some(id) {
                // The menu of a selected object acts on the whole selection.
                out.push(if model.home.extra.contains(&id) {
                    Action::Extend(id)
                } else {
                    Action::Select(Some(id))
                });
            }
            if !model.read_only() {
                response.context_menu(|ui| object_menu(ui, model, id, out));
            }
            if response.double_clicked() {
                out.push(Action::Focus(id));
            }

            let p = ui.painter();
            if selected || response.hovered() {
                p.rect_filled(
                    rect.shrink2(vec2(0., 1.)),
                    5,
                    if selected { ACTIVE } else { HOVER },
                );
            }
            if selected {
                p.rect_filled(
                    Rect::from_center_size(rect.left_center() + vec2(2., 0.), vec2(3., 18.)),
                    2,
                    CYAN,
                );
            }
            let center = rect.left_center() + vec2(24. + indent, 0.);
            if depth > 0. {
                p.vline(center.x - 23., rect.y_range(), (1., theme().border));
            }
            icon(
                p,
                center,
                15.,
                object_icon(entity),
                if selected { CYAN } else { theme().mid },
            );
            let clipped = p.with_clip_rect(rect.shrink2(vec2(20., 0.)));
            label(
                &clipped,
                center + vec2(15., 0.),
                name,
                13.,
                if selected { CYAN } else { theme().text },
            );
            if !entity.components.marker() {
                p.circle_filled(rect.right_center() - vec2(12., 0.), 4., srgb(entity.color));
            }
            if entity.components.hidden || entity.components.locked {
                p.text(
                    rect.right_center() - vec2(23., 0.),
                    Align2::RIGHT_CENTER,
                    if entity.components.hidden {
                        tr("Hidden", "Gizli")
                    } else {
                        tr("Locked", "Kilitli")
                    },
                    FontId::proportional(11.),
                    CYAN,
                );
            }
            response.on_hover_text(format!(
                "{}\n{}",
                entity.name,
                tr(
                    "F to focus · Ctrl + click to select more",
                    "F ile odaklan · Ctrl + tık ile çoklu seç"
                )
            ));
            if let Some(node) = self.nodes.get_mut(&id) {
                let key = format!("{path}/{id:?}");
                if reveal && node.selected {
                    panels.expanded.insert(key.clone());
                }
                let open = panels.expanded.contains(&key);
                let arrow = Rect::from_center_size(center - vec2(13., 0.), vec2(15., 20.));
                icon(
                    p,
                    arrow.center(),
                    12.,
                    if open { Icon::Down } else { Icon::Right },
                    CYAN,
                );
                if click(ui, arrow, ("expand", id)).clicked() {
                    if open {
                        panels.expanded.remove(&key);
                    } else {
                        panels.expanded.insert(key.clone());
                    }
                }
                if open {
                    node.draw(ui, &key, panels, model, out);
                }
            }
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
                    out.push(Action::Select(None));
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
                theme().dim,
            );
            icon(
                p,
                center + vec2(19., 0.),
                16.,
                Icon::Folder,
                if open { CYAN } else { theme().mid },
            );
            label(p, center + vec2(34., 0.), name, 13.5, theme().text);
            p.text(
                rect.right_center() - vec2(7., 0.),
                Align2::RIGHT_CENTER,
                folder.count.to_string(),
                FontId::monospace(11.),
                theme().dim,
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
    icon(&p, c, 17., Icon::Layers, CYAN);
    label(
        &p,
        c + vec2(17., 0.),
        tr("Scene", "Sahne"),
        15.,
        theme().text,
    );
    let count = model.project.entities().len().to_string();
    let badge = Rect::from_center_size(c + vec2(82., 0.), vec2(15. + count.len() as f32 * 7., 19.));
    p.rect_filled(badge, 6, ACTIVE);
    p.text(
        badge.center(),
        Align2::CENTER_CENTER,
        count,
        FontId::monospace(11.),
        CYAN,
    );
    if !model.read_only() {
        let add = Rect::from_center_size(header.right_center() - vec2(27., 0.), vec2(29., 26.));
        let resp = button(ui, add, "add", Icon::Plus, "", false)
            .on_hover_text(tr("Add primitive", "Temel şekil ekle"));
        Popup::menu(&resp).show(|ui| primitive_menu(ui, model, out));
    }
    let scenes = row(ui, 29.).shrink2(vec2(12., 2.));
    let name = model.project.active_scene();
    let title = if name == model.project.startup_scene() {
        format!("★ {name}")
    } else {
        name.to_owned()
    };
    let response = click(ui, scenes, "scene_menu");
    // People who only look around still choose the scene they see.
    let watching = model.read_only()
        && !model.playing
        && model.assistant.review.as_ref().is_none_or(|r| !r.preview);
    let enabled = !model.read_only() || watching;
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, &title));
    p.rect(
        scenes,
        6,
        if response.hovered() {
            HOVER
        } else {
            theme().header
        },
        (1., theme().border),
        StrokeKind::Inside,
    );
    let clip = Rect::from_min_max(scenes.min, scenes.max - vec2(24., 0.));
    label(
        &p.with_clip_rect(clip),
        scenes.left_center() + vec2(10., 0.),
        &title,
        13.,
        theme().text,
    );
    icon(
        &p,
        scenes.right_center() - vec2(13., 0.),
        11.,
        Icon::Down,
        theme().mid,
    );
    let response = response.on_hover_text(tr(
        "Open or create scenes and choose the first one (★)",
        "Sahne açın, oluşturun veya başlangıç sahnesini (★) seçin",
    ));
    if enabled {
        // A menu normally closes with every click, also with the one into the field for the name.
        let menu = Popup::menu(&response).close_behavior(PopupCloseBehavior::CloseOnClickOutside);
        menu.show(|ui| {
            use rengine_core::SceneCommand as C;
            ui.set_width(218.);
            ScrollArea::vertical().max_height(162.).show(ui, |ui| {
                for scene in model.project.scene_names() {
                    let label = if model.project.startup_scene() == scene {
                        format!("★ {scene}")
                    } else {
                        scene.to_owned()
                    };
                    if ui.selectable_label(scene == name, label).clicked() && scene != name {
                        panels.filter.clear();
                        out.push(Action::Scene(C::Open(scene.into())));
                        ui.close();
                    }
                }
            });
            if watching {
                return;
            }
            if ui
                .add_enabled(
                    name != model.project.startup_scene(),
                    Button::new(tr("Make this the first scene", "Başlangıç sahnesi yap")),
                )
                .clicked()
            {
                out.push(Action::Scene(C::Startup(name.into())));
                ui.close();
            }
            ui.separator();
            let key = ui.id().with("scene_name");
            let mut draft = ui
                .data_mut(|s| s.get_temp::<String>(key))
                .unwrap_or_default();
            ui.add(
                TextEdit::singleline(&mut draft).hint_text(tr("New scene name", "Yeni sahne adı")),
            );
            ui.data_mut(|s| s.insert_temp(key, draft.clone()));
            let valid = !draft.trim().is_empty()
                && !model
                    .project
                    .scene_names()
                    .any(|n| n.to_lowercase() == draft.trim().to_lowercase());
            for (title, cmd) in [
                (
                    tr("Create an empty scene", "Boş sahne oluştur"),
                    C::New(draft.trim().into()),
                ),
                (
                    tr("Copy this scene", "Bu sahneyi şablon olarak kullan"),
                    C::Copy(draft.trim().into()),
                ),
            ] {
                if ui.add_enabled(valid, Button::new(title)).clicked() {
                    panels.filter.clear();
                    out.push(Action::Scene(cmd));
                    ui.data_mut(|s| s.remove::<String>(key));
                    ui.close();
                }
            }
            ui.separator();
            let mut alt = model.project.alternate_keys();
            if crate::controls::tick(ui, &mut alt, tr("Game keys · ZQSD", "Oyun tuşları · ZQSD"))
                .on_hover_text(tr(
                    "WASD when off. Arrow keys always work.",
                    "Kapalıyken WASD. Ok tuşları her zaman etkin.",
                ))
                .changed()
            {
                out.push(Action::Scene(C::AlternateKeys(alt)));
            }
            ui.weak(tr(
                "Ctrl+S saves every scene.",
                "Ctrl+S tüm sahneleri kaydeder.",
            ));
        });
    }
    if model
        .project
        .entities()
        .values()
        .any(|e| e.gameplay == Some(rengine_core::Gameplay::Player))
        && !model.read_only()
    {
        let b = row(ui, 36.).shrink2(vec2(10., 4.));
        if ui
            .place(
                b,
                Button::new(
                    egui::RichText::new(tr("+ Add a coin", "+ Toplanabilir ekle")).color(CYAN),
                )
                .fill(ACTIVE),
            )
            .clicked()
        {
            panels.filter.clear();
            out.push(Action::AddPickup);
        }
    }
    let search = row(ui, 30.).shrink2(vec2(12., 0.));
    p.rect(
        search,
        6,
        theme().inset,
        (1., theme().border),
        StrokeKind::Inside,
    );
    icon(
        &p,
        search.left_center() + vec2(14., 0.),
        14.,
        Icon::Search,
        theme().dim,
    );
    let input = Rect::from_min_max(search.min + vec2(25., 0.), search.max - vec2(22., 0.));
    let response = ui.place(
        input,
        TextEdit::singleline(&mut panels.filter)
            .vertical_align(egui::Align::Center)
            .frame(false)
            .hint_text(tr("Filter objects", "Nesneleri filtrele"))
            .font(FontId::proportional(13.)),
    );
    if response.has_focus() {
        p.rect_stroke(search, 6, (1., CYAN), StrokeKind::Inside);
    }
    if !panels.filter.is_empty() {
        let clear = Rect::from_center_size(search.right_center() - vec2(13., 0.), vec2(21., 20.));
        icon(&p, clear.center(), 13., Icon::Close, theme().mid);
        if click(ui, clear, "clear").clicked() {
            panels.filter.clear();
        }
    }
    let filter = panels.filter.trim().to_lowercase();
    let mut tree = Folder::default();
    for (&id, item) in model.project.entities() {
        if filter.is_empty() || item.name.to_lowercase().contains(&filter) {
            let mut ancestors = Vec::new();
            let mut next = item.components.parent;
            while let Some(uid) = next {
                ancestors.push(uid);
                next = model
                    .project
                    .entities()
                    .get(&uid)
                    .and_then(|d| d.components.parent);
            }
            let name = if ancestors.is_empty() || !filter.is_empty() {
                &item.name
            } else {
                item.name.rsplit(" / ").next().unwrap_or_default()
            };
            let mut branch = &mut tree;
            if filter.is_empty() {
                for uid in ancestors.into_iter().rev() {
                    let parent = &model.project.entities()[&uid];
                    if parent.components.parent.is_none() {
                        let mut parts = parent.name.split(" / ").peekable();
                        while let Some(part) = parts.next() {
                            if parts.peek().is_none() {
                                break;
                            }
                            branch.count += 1;
                            branch.selected |= Some(id) == model.selected;
                            branch = branch.children.entry(part).or_default();
                        }
                    }
                    branch.count += 1;
                    branch.selected |= Some(id) == model.selected;
                    branch = branch.nodes.entry(uid).or_default();
                }
            }
            branch.add(name, id, item, Some(id) == model.selected);
        }
    }
    let split = r.bottom() - crate::file_height(r.height());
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
                    tr(
                        "Add a primitive to start.",
                        "Başlamak için bir şekil ekleyin.",
                    )
                } else {
                    tr("No matches", "Eşleşme yok")
                });
            }
            tree.draw(ui, "", panels, model, out);
        });
    p.rect_filled(
        Rect::from_min_max(pos2(r.left(), split), r.max),
        0,
        theme().header,
    );
    line(&p, r, split);
    let left = pos2(r.left() + 21., split + 23.);
    icon(&p, left, 17., Icon::Folder, CYAN);
    label(
        &p,
        left + vec2(17., 0.),
        tr("Project Files", "Proje dosyaları"),
        15.,
        theme().text,
    );
    let area = Rect::from_min_max(pos2(r.left() + 10., split + 42.), r.max - vec2(9., 6.));
    let mut files = ui.new_child(UiBuilder::new().max_rect(area).id_salt("resources"));
    files.set_clip_rect(area.intersect(ui.clip_rect()));
    files.spacing_mut().item_spacing.y = 4.;
    files.horizontal(|ui| {
        if ui
            .add_enabled(!model.read_only(), Button::new(tr("Import", "İçe aktar")))
            .clicked()
        {
            out.push(Action::Import(false, None));
        }
        if ui.small_button("scene.json").clicked() {
            panels.preview = serde_json::to_string_pretty(model.project).unwrap_or_default();
            panels.dialog = Some(Dialog::Snapshot);
        }
    });
    if model.home.importing {
        files.horizontal(|ui| {
            ui.spinner();
            let progress = model.home.progress;
            ui.label(if model.home.choosing {
                tr("Choosing a file…", "Dosya seçiliyor…").to_owned()
            } else if progress == 100 {
                tr("Preparing…", "Hazırlanıyor…").to_owned()
            } else {
                tr("{}%", "%{}").replace("{}", &progress.to_string())
            });
            if !model.home.choosing && ui.button(tr("Cancel", "İptal")).clicked() {
                out.push(Action::CancelImport);
            }
            if model.home.waiting > 0 {
                ui.weak(format!("+{}", model.home.waiting))
                    .on_hover_text(tr("Files in the queue", "Sıradaki dosyalar"));
            }
        });
    }
    files.add(
        TextEdit::singleline(&mut panels.asset_filter)
            .margin(egui::Margin::symmetric(8, 5))
            .hint_text(tr("Search folders and files", "Klasör / dosya ara")),
    );
    ScrollArea::vertical()
        .id_salt("library")
        .show(&mut files, |ui| {
            if model.project.resources().is_empty() {
                ui.weak("GLB · glTF · PNG · JPG · WAV");
                ui.weak(tr(
                    "Drop files here from Explorer.",
                    "Dosyaları Dosya Gezgini’nden buraya bırakın.",
                ));
            }
            let mut sorted = model.project.resources().iter().collect::<Vec<_>>();
            let search = panels.asset_filter.trim().to_lowercase();
            panels
                .thumbnails
                .retain(|key, _| model.home.thumbs.contains_key(key));
            let mut folder = String::new();
            let mut expanded = true;
            sorted.sort_by_key(|(_, r)| (r.name.rsplit_once('/').map(|s| s.0), &r.name));
            for (id, r) in sorted {
                if !r.name.to_lowercase().contains(&search) {
                    continue;
                }
                let (path, leaf) = r.name.rsplit_once('/').unwrap_or(("", &r.name));
                if path != folder {
                    folder = path.to_owned();
                    expanded = true;
                    if !path.is_empty() {
                        let key = ui.id().with(("folder", path));
                        expanded = !search.is_empty()
                            || ui.data_mut(|s| s.get_temp::<bool>(key)).unwrap_or(true);
                        let r = row(ui, 24.);
                        let response = click(ui, r, ("folder-row", path));
                        if response.hovered() {
                            ui.painter().rect_filled(r, 5, HOVER);
                        }
                        let arrow = if expanded { Icon::Down } else { Icon::Right };
                        let c = r.left_center() + vec2(8., 0.);
                        icon(ui.painter(), c, 11., arrow, theme().dim);
                        label(ui.painter(), c + vec2(12., 0.), path, 13., theme().text);
                        if response.clicked() {
                            expanded = !expanded;
                            ui.data_mut(|s| s.insert_temp(key, expanded));
                        }
                    }
                }
                if !expanded {
                    continue;
                }
                ui.push_id(id, |ui| {
                    let kind = match r.kind {
                        rengine_core::Kind::Model => tr("3D", "3B"),
                        rengine_core::Kind::Texture => tr("Texture", "Doku"),
                        rengine_core::Kind::Audio => tr("Sound", "Ses"),
                    };
                    let (rect, response) = ui.allocate_exact_size(
                        vec2(ui.available_width(), 42.),
                        egui::Sense::click_and_drag(),
                    );
                    if response.hovered() {
                        ui.painter().rect_filled(rect, 5, HOVER);
                    }
                    let tile = Rect::from_min_size(rect.min + vec2(1., 3.), vec2(36., 36.));
                    if let Some(im) = model.home.thumbs.get(&r.source) {
                        let handle = panels.thumbnails.entry(r.source).or_insert_with(|| {
                            ui.ctx()
                                .load_texture("asset", im.clone(), Default::default())
                        });
                        ui.painter().image(
                            handle.id(),
                            tile,
                            Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
                            egui::Color32::WHITE,
                        );
                    } else {
                        icon(ui.painter(), tile.center(), 18., Icon::Color, RED);
                    }
                    label(
                        ui.painter(),
                        rect.min + vec2(42., 12.),
                        leaf,
                        13.,
                        theme().text,
                    );
                    label(ui.painter(), rect.min + vec2(42., 30.), kind, 11., CYAN);
                    if model.read_only() {
                        return;
                    }
                    response.dnd_set_drag_payload(*id);
                    if response.double_clicked() {
                        out.push(Action::Place(*id));
                    }
                    response.context_menu(|ui| {
                        let count = model
                            .project
                            .all_objects()
                            .filter(|d| {
                                d.shape == Shape::Mesh(*id)
                                    || d.components.texture == Some(*id)
                                    || d.components.sound == Some(*id)
                            })
                            .count();
                        ui.strong(format!(
                            "{kind} · {} {count}",
                            tr("Objects using it:", "Kullanan nesne:")
                        ));
                        if count > 0 {
                            ui.weak(tr(
                                "Importing again updates all of them.",
                                "Yeniden içe aktarma hepsini günceller.",
                            ));
                        }
                        if r.kind == rengine_core::Kind::Model
                            && ui
                                .button(tr("Place in the scene", "Sahneye yerleştir"))
                                .clicked()
                        {
                            out.push(Action::Place(*id));
                            ui.close();
                        }
                        if ui.button(tr("Attach to chat", "Sohbete ekle")).clicked() {
                            out.push(Action::Attach(Some(*id)));
                            ui.close();
                        }
                        if ui
                            .button(tr("Import again…", "Yeniden içe aktar…"))
                            .clicked()
                        {
                            out.push(Action::Import(false, Some(*id)));
                            ui.close();
                        }
                        let remove = Button::new(tr("Remove from the project", "Projeden kaldır"));
                        if ui
                            .add_enabled(count == 0, remove)
                            .on_disabled_hover_text(tr(
                                "Remove or change the objects that use it first.",
                                "Önce bunu kullanan nesneleri kaldırın veya değiştirin.",
                            ))
                            .clicked()
                        {
                            out.push(Action::Unlink(*id));
                            ui.close();
                        }
                        let more = tr("Name, folder and settings", "Ad, klasör ve ayarlar");
                        ui.collapsing(more, |ui| {
                            let key = ui.id().with(r.source);
                            let mut next = menu_draft(ui, key).unwrap_or_else(|| r.clone());
                            ui.label(tr("Folder/name", "Klasör/ad"));
                            ui.text_edit_singleline(&mut next.name);
                            if r.kind == rengine_core::Kind::Model {
                                ui.label(tr("Scale of new objects", "Yeni nesnelerin ölçeği"));
                                ui.add(
                                    egui::DragValue::new(&mut next.scale)
                                        .speed(0.01)
                                        .range(0.001..=1000.),
                                );
                                crate::controls::tick(
                                    ui,
                                    &mut next.z_up,
                                    tr("Z is up", "Z yukarı"),
                                );
                            }
                            if r.kind == rengine_core::Kind::Texture {
                                crate::controls::tick(
                                    ui,
                                    &mut next.preserve_tint,
                                    tr("Keep the object color", "Uygularken nesne rengini koru"),
                                );
                            }
                            if r.kind == rengine_core::Kind::Audio {
                                crate::controls::tick(ui, &mut next.looped, tr("Loop", "Döngü"));
                                ui.add(egui::Slider::new(&mut next.gain_db, -60..=0).text("dB"));
                            }
                            keep_menu_draft(ui, key, next.clone());
                            if ui.button(tr("Apply", "Uygula")).clicked() {
                                out.push(Action::Resource(*id, next));
                                ui.close();
                            }
                        });
                    });
                    response.on_hover_text(tr(
                        "Drag into the scene or chat · Right-click for more",
                        "Sahneye veya sohbete sürükle · Diğer işlemler için sağ tık",
                    ));
                });
            }
        });
}

pub(crate) fn primitive_menu(ui: &mut Ui, model: &PanelModel<'_>, out: &mut Vec<Action>) {
    ui.set_width(174.);
    ui.menu_button("Model", |ui| {
        let mut empty = true;
        for (&id, r) in model.project.resources() {
            if r.kind == rengine_core::Kind::Model {
                empty = false;
                if ui.button(&r.name).clicked() {
                    out.push(Action::Place(id));
                    ui.close();
                }
            }
        }
        if empty {
            ui.weak(tr(
                "Add a model to Project Files first.",
                "Önce Proje dosyaları’na bir model ekleyin.",
            ));
        }
    });
    let entry = |ui: &mut Ui, symbol, name| {
        let r = row(ui, 28.);
        let resp = click(ui, r, name);
        if resp.hovered() {
            ui.painter().rect_filled(r, 5, HOVER);
        }
        let c = r.left_center() + vec2(14., 0.);
        icon(ui.painter(), c, 16., symbol, CYAN);
        label(ui.painter(), c + vec2(16., 0.), name, 13.5, theme().text);
        if resp.clicked() {
            ui.close();
        }
        resp.clicked()
    };
    for host in Host::ALL {
        if entry(
            ui,
            Icon::Host(host),
            tr(host.label(false), host.label(true)),
        ) {
            out.push(Action::Create(host));
        }
    }
    ui.separator();
    ui.weak(tr("Add primitive", "Temel şekil ekle"));
    for shape in [
        Shape::Cube,
        Shape::Sphere,
        Shape::Cylinder,
        Shape::Cone,
        Shape::Plane,
    ] {
        if entry(ui, Icon::Primitive(shape), type_name(shape)) {
            out.push(Action::Spawn(shape));
        }
    }
}

pub(crate) fn object_menu(ui: &mut Ui, m: &PanelModel<'_>, id: EntityUid, out: &mut Vec<Action>) {
    let Some(d) = m.project.entities().get(&id) else {
        return;
    };
    let many = m.selected == Some(id) && !m.home.extra.is_empty();
    ui.set_width(196.);
    if many {
        ui.strong(format!(
            "{} {}",
            m.home.extra.len() + 1,
            tr("objects selected", "nesne seçili")
        ));
    } else {
        ui.strong(d.name.rsplit(" / ").next().unwrap_or_default());
    }
    if ui.button(tr("Focus    F", "Odaklan    F")).clicked() {
        out.push(Action::Focus(id));
        ui.close();
    }
    let locked = d.components.locked;
    let lock = if locked {
        tr("Unlock", "Kilidi aç")
    } else {
        tr("Lock", "Kilitle")
    };
    if ui.button(lock).clicked() {
        out.push(Action::Lock(id, !locked));
        ui.close();
    }
    let entities = m.project.entities();
    ui.add_enabled_ui(!locked, |ui| {
        let hidden = d.components.hidden;
        let hide = if hidden {
            tr("Show", "Göster")
        } else {
            tr("Hide", "Gizle")
        };
        if ui.button(hide).clicked() {
            out.push(Action::Hide(id, !hidden));
            ui.close();
        }
        ui.menu_button(tr("Rename", "Yeniden adlandır"), |ui| {
            let key = ui.id().with(id);
            let mut text = menu_draft(ui, key).unwrap_or_else(|| d.name.clone());
            let field = name_field(ui, &mut text);
            let enter = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            keep_menu_draft(ui, key, text.clone());
            if ui.button(tr("Apply", "Uygula")).clicked() || enter {
                let mut next = d.clone();
                next.name = text.trim().into();
                out.push(Action::Edit(id, next));
                ui.close();
            }
        });
        ui.menu_button(tr("Parent", "Üst nesne"), |ui| {
            if ui
                .add_enabled(
                    many || d.components.parent.is_some(),
                    Button::new(tr("None", "Yok (köke taşı)")),
                )
                .clicked()
            {
                out.push(Action::Parent(id, None));
                ui.close();
            }
            // An object cannot move below itself or one of its own members.
            let above = |id: EntityUid| entities.get(&id)?.components.parent;
            let mut hosts: Vec<_> = entities
                .iter()
                .filter(|(key, _)| {
                    !std::iter::successors(Some(**key), |key| above(*key)).any(|key| key == id)
                })
                .map(|(key, p)| (p.name.as_str(), *key))
                .collect();
            hosts.sort_unstable();
            ScrollArea::vertical().max_height(200.).show(ui, |ui| {
                for (name, key) in hosts {
                    let current = d.components.parent == Some(key);
                    if ui.selectable_label(current, name).clicked() {
                        out.push(Action::Parent(id, Some(key)));
                        ui.close();
                    }
                }
            });
        });
        let group = d.components.empty
            && entities
                .values()
                .any(|member| member.components.parent == Some(id));
        let ungroup = tr("Ungroup    Ctrl+Shift+G", "Grubu çöz    Ctrl+Shift+G");
        if group && ui.button(ungroup).clicked() {
            out.push(Action::Ungroup(id));
            ui.close();
        }
        for (text, a) in [
            (tr("Group    Ctrl+G", "Grupla    Ctrl+G"), Action::Group(id)),
            (
                tr("Duplicate    Ctrl+D", "Çoğalt    Ctrl+D"),
                Action::Duplicate(id),
            ),
            (tr("Copy    Ctrl+C", "Kopyala    Ctrl+C"), Action::Copy(id)),
            (tr("Paste    Ctrl+V", "Yapıştır    Ctrl+V"), Action::Paste),
            (tr("Delete    Del", "Sil    Del"), Action::Delete(id)),
            (tr("Undo    Ctrl+Z", "Geri al    Ctrl+Z"), Action::Undo),
        ] {
            if ui.button(text).clicked() {
                out.push(a);
                ui.close();
            }
        }
    });
    ui.menu_button(tr("+ Add", "+ Ekle"), |ui| primitive_menu(ui, m, out));
}
