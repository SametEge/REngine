//! First page: a place to add skills, the ones of this project, and the built-in ones.

use egui::{Button, FontId, Frame, RichText, Shape, TextEdit, Ui, WidgetInfo, WidgetType, vec2};
use rengine_skills::Skill;

use super::{Command, Page, Pick, State, View, parts};
use crate::{
    AssistantView,
    assistant::{heading, primary},
    controls::*,
};

/// Built-in skills keep their own setup, so the click leaves this window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Exit {
    Meshy,
    Blender,
    /// The author has turned the skill off there.
    Settings,
}

/// A search is worth its room once there is something to choose from.
const SEARCH_FROM: usize = 2;

impl State {
    pub(super) fn list(
        &mut self,
        ui: &mut Ui,
        view: &View,
        assistant: &AssistantView,
    ) -> Option<Exit> {
        self.add(ui, view);
        if !view.skills.is_empty() {
            self.installed(ui, view);
        }
        built_in(ui, assistant)
    }

    /// Drop target with the two dialogs next to it. Larger while the project is empty.
    fn add(&mut self, ui: &mut Ui, view: &View) {
        let empty = view.skills.is_empty();
        let shown = Frame::new()
            .inner_margin(if empty { 22 } else { 14 })
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                if empty {
                    let title = tr(
                        "No skills in this project yet",
                        "Bu projede henüz beceri yok",
                    );
                    ui.label(heading(ui, title, 19.));
                }
                ui.label(tr(
                    "Drop a SKILL.md, a skill folder or a ZIP archive here.",
                    "SKILL.md dosyasını, beceri klasörünü veya ZIP arşivini buraya bırakın.",
                ));
                parts::small(
                    ui,
                    tr(
                        "First you see what it contains and what it asks for. Then you decide.",
                        "Önce içeriğini ve istediği izinleri görürsünüz. Sonra karar verirsiniz.",
                    ),
                );
                ui.add_space(2.);
                self.pick_buttons(ui, view, empty);
            });
        let r = shown.response.rect;
        let corners = [
            r.left_top(),
            r.right_top(),
            r.right_bottom(),
            r.left_bottom(),
            r.left_top(),
        ];
        ui.painter()
            .extend(Shape::dashed_line(&corners, (1., theme().field), 6., 5.));
    }

    /// Both ways to a package. Windows cannot offer files and folders in one dialog.
    pub(super) fn pick_buttons(&mut self, ui: &mut Ui, view: &View, main: bool) {
        let ready = self.free;
        ui.horizontal_wrapped(|ui| {
            let file = tr("Choose file…", "Dosya seç…");
            let chosen = if main {
                primary(ui, file, ready)
            } else {
                ui.add_enabled(ready, Button::new(file))
                    .on_disabled_hover_text(view.obstacle())
                    .clicked()
            };
            if chosen {
                self.send(Command::Choose(Pick::File));
            }
            if ui
                .add_enabled(ready, Button::new(tr("Choose folder…", "Klasör seç…")))
                .on_disabled_hover_text(view.obstacle())
                .clicked()
            {
                self.send(Command::Choose(Pick::Folder));
            }
        });
    }

    fn installed(&mut self, ui: &mut Ui, view: &View) {
        parts::section(
            ui,
            &format!(
                "{} · {}",
                tr("In this project", "Bu projede"),
                view.skills.len()
            ),
        );
        if view.skills.len() < SEARCH_FROM {
            self.search.clear();
        } else {
            ui.add(
                TextEdit::singleline(&mut self.search)
                    .id_salt("skill-search")
                    .margin(egui::Margin::symmetric(8, 5))
                    .char_limit(80)
                    .desired_width(ui.available_width().min(360.))
                    .hint_text(tr("Search skills", "Beceri ara")),
            );
        }
        let wanted = parts::fold(self.search.trim());
        let found: Vec<_> = view
            .skills
            .iter()
            .filter(|skill| wanted.is_empty() || matches(skill, &wanted))
            .collect();
        if found.is_empty() {
            ui.label(
                tr("No skill matches “{}”.", "“{}” ile eşleşen beceri yok.").replacen(
                    "{}",
                    self.search.trim(),
                    1,
                ),
            );
            if ui.button(tr("Clear search", "Aramayı temizle")).clicked() {
                self.search.clear();
            }
            return;
        }
        Frame::new()
            .fill(theme().inset)
            .stroke((1., theme().border))
            .corner_radius(10)
            .inner_margin(4)
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.;
                for (i, skill) in found.into_iter().enumerate() {
                    if i > 0 {
                        let gap = row(ui, 5.);
                        line(ui.painter(), gap.shrink2(vec2(10., 0.)), gap.center().y);
                    }
                    self.entry(ui, skill, view);
                }
            });
    }

    fn entry(&mut self, ui: &mut Ui, skill: &Skill, view: &View) {
        let r = row(ui, 60.);
        let name = format!("/{}", skill.name);
        let hit = parts::target(ui, r, ("skill", &skill.name), |enabled| {
            WidgetInfo::labeled(WidgetType::Button, enabled, &name)
        });
        if hit.hovered() {
            ui.painter().rect_filled(r, 8, HOVER);
        }
        // The switch lies on top of the row and takes its own clicks.
        let end = r.right_center() - vec2(30., 0.);
        let area = egui::Rect::from_center_size(end, vec2(48., 34.));
        let used = ui
            .add_enabled_ui(self.free && skill.package.is_some(), |ui| {
                let hit = parts::target(ui, area, ("switch", &skill.name), |enabled| {
                    WidgetInfo::selected(WidgetType::Checkbox, enabled, skill.enabled, &name)
                });
                parts::paint_switch(ui, end, skill.enabled, hit.hovered());
                hit.on_hover_text(if skill.enabled {
                    tr("Stop offering it in the chat", "Sohbette sunmayı durdur")
                } else {
                    tr("Offer it in the chat", "Sohbette sun")
                })
                .clicked()
            })
            .inner;
        if used {
            self.send(Command::Enable(skill.name.clone(), !skill.enabled));
        }

        let roomy = r.width() > 420.;
        let mut right = area.left() - 6.;
        if roomy {
            let state = ui.painter().text(
                egui::pos2(right, r.center().y),
                egui::Align2::RIGHT_CENTER,
                parts::state_text(skill.enabled),
                FontId::proportional(parts::SMALL),
                theme().mid,
            );
            right = state.left() - 14.;
        }
        let left = r.left() + 14.;
        let upper = egui::pos2(left, r.top() + 19.);
        let used = parts::clipped(ui, upper, right - left, &name, 16., theme().text);
        let mut x = left + used + 10.;
        let label = skill
            .manifest()
            .and_then(|manifest| manifest.version.as_deref());
        let tags = [
            (label.unwrap_or_default(), theme().dim),
            (
                if view.active.as_ref() == Some(&skill.name) {
                    tr("In the chat", "Sohbette")
                } else {
                    ""
                },
                VIOLET,
            ),
        ];
        for (text, color) in tags.into_iter().filter(|(text, _)| !text.is_empty()) {
            if x + 30. < right {
                x += parts::clipped(
                    ui,
                    egui::pos2(x, upper.y),
                    right - x,
                    text,
                    parts::SMALL,
                    color,
                ) + 10.;
            }
        }
        let (text, color) = match skill.manifest() {
            Some(manifest) => (manifest.description.as_str(), theme().mid),
            None => (
                tr(
                    "The stored files are damaged. Open it to repair.",
                    "Kayıtlı dosyalar bozuk. Onarmak için açın.",
                ),
                RED,
            ),
        };
        parts::clipped(
            ui,
            egui::pos2(left, r.top() + 41.),
            right - left,
            text,
            14.,
            color,
        );
        if hit.clicked() {
            self.open(Page::Details(skill.name.clone()));
        }
    }
}

fn matches(skill: &Skill, wanted: &str) -> bool {
    parts::fold(&skill.name).contains(wanted)
        || skill
            .manifest()
            .is_some_and(|manifest| parts::fold(&manifest.description).contains(wanted))
}

/// Meshy and Blender belong to the editor. They have permissions of their own, are set up
/// elsewhere and cannot be removed.
fn built_in(ui: &mut Ui, v: &AssistantView) -> Option<Exit> {
    parts::section(ui, tr("Built into REngine", "REngine ile gelenler"));
    let mut exit = None;
    let user = &v.settings.user;
    let off = tr("Off in Settings", "Ayarlarda kapalı");
    let setup = tr("Not set up", "Kurulmadı");
    let entries = [
        (
            "Meshy 3D",
            tr(
                "Creates 3D objects and playable characters. Uses Meshy credits.",
                "3B nesne ve oynanabilir karakter oluşturur. Meshy kredisi harcar.",
            ),
            match (user.meshy, v.meshy.is_some()) {
                (false, _) => (off, Exit::Settings),
                (true, true) => (tr("Connected", "Bağlı"), Exit::Meshy),
                (true, false) => (setup, Exit::Meshy),
            },
        ),
        (
            "Blender",
            tr(
                "Builds and simplifies models on this computer.",
                "Bu bilgisayarda model üretir ve sadeleştirir.",
            ),
            match (user.blender, v.blender.is_some()) {
                (false, _) => (off, Exit::Settings),
                (true, true) => (tr("Ready", "Hazır"), Exit::Blender),
                (true, false) => (setup, Exit::Blender),
            },
        ),
    ];
    Frame::new()
        .fill(theme().inset)
        .stroke((1., theme().border))
        .corner_radius(10)
        .inner_margin(4)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.;
            for (i, (name, what, (state, target))) in entries.into_iter().enumerate() {
                if i > 0 {
                    let gap = row(ui, 5.);
                    line(ui.painter(), gap.shrink2(vec2(10., 0.)), gap.center().y);
                }
                let r = row(ui, 60.);
                let hit = parts::target(ui, r, name, |enabled| {
                    WidgetInfo::labeled(WidgetType::Button, enabled, format!("{name} · {state}"))
                });
                if hit.hovered() {
                    ui.painter().rect_filled(r, 8, HOVER);
                }
                let left = r.left() + 14.;
                let right = r.right() - 34.;
                let upper = egui::pos2(left, r.top() + 19.);
                let used = parts::clipped(ui, upper, right - left, name, 16., theme().text);
                let x = left + used + 10.;
                let on = matches!(target, Exit::Meshy if v.meshy.is_some())
                    || matches!(target, Exit::Blender if v.blender.is_some());
                let color = if on { CYAN } else { theme().dim };
                parts::clipped(
                    ui,
                    egui::pos2(x, upper.y),
                    right - x,
                    state,
                    parts::SMALL,
                    color,
                );
                let lower = egui::pos2(left, r.top() + 41.);
                parts::clipped(ui, lower, right - left, what, 14., theme().mid);
                let end = r.right_center() - vec2(17., 0.);
                icon(ui.painter(), end, 13., Icon::Right, theme().mid);
                if hit.clicked() {
                    exit = Some(target);
                }
            }
        });
    exit
}

/// Text for the settings, with a way into this window. False keeps unsaved settings safe.
pub(crate) fn settings_row(ui: &mut Ui, view: &View, free: bool) -> bool {
    let on = view.skills.iter().filter(|skill| skill.ready()).count();
    let text = if view.skills.is_empty() {
        tr(
            "Instructions from others can guide the chat. None is installed.",
            "Başkalarının talimatları sohbete yol gösterebilir. Kurulu beceri yok.",
        )
        .to_owned()
    } else {
        tr("{} installed, {} turned on", "{} kurulu, {} açık")
            .replacen("{}", &view.skills.len().to_string(), 1)
            .replacen("{}", &on.to_string(), 1)
    };
    ui.label(RichText::new(text).color(theme().mid));
    ui.add_enabled(free, Button::new(tr("Manage skills…", "Becerileri yönet…")))
        .on_disabled_hover_text(tr(
            "Save or cancel your changes first.",
            "Önce değişiklikleri kaydedin veya iptal edin.",
        ))
        .clicked()
}
