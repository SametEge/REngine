//! One installed skill: what it is, what it may suggest, and its kept versions.

use egui::{Button, Context, Frame, Label, Modal, RichText, Ui, vec2};
use rengine_skills::{Package, Skill, chat};

use super::{Command, Page, Pick, State, View, parts};
use crate::{
    assistant::{heading, primary},
    controls::*,
};

impl State {
    pub(super) fn details(&mut self, ui: &mut Ui, skill: &Skill, view: &View) {
        let ready = self.free;
        match skill.manifest() {
            Some(manifest) => {
                ui.add(Label::new(&manifest.description).wrap());
            }
            None => parts::banner(
                ui,
                tr(
                    "The stored files are damaged. Add the skill again, or go back to an earlier version.",
                    "Kayıtlı dosyalar bozuk. Beceriyi yeniden ekleyin veya önceki bir sürüme dönün.",
                ),
                parts::Tone::Failed,
            ),
        }
        self.actions(ui, skill, view);

        let mut facts = vec![
            (
                tr("Version", "Sürüm"),
                parts::version_text(
                    skill.version().and_then(|version| version.label.as_deref()),
                    &skill.current,
                ),
            ),
            (
                tr("Source", "Kaynak"),
                skill
                    .version()
                    .map(|version| parts::source_text(&version.source))
                    .unwrap_or_default(),
            ),
            (
                tr("Added", "Eklenme"),
                skill
                    .version()
                    .map(|version| parts::day(version.added))
                    .unwrap_or_default(),
            ),
        ];
        if let Some(manifest) = skill.manifest() {
            facts.extend(parts::claims(manifest));
        }
        parts::facts(ui, &facts);

        if let Some(manifest) = skill.manifest() {
            parts::section(ui, tr("In the chat", "Sohbette"));
            ui.add_enabled_ui(ready, |ui| {
                ui.spacing_mut().item_spacing.y = 0.;
                let name = tr("Available as /{}", "/{} olarak kullanılabilir").replacen(
                    "{}",
                    &skill.name,
                    1,
                );
                if parts::switch_row(ui, "skill-enabled", &name, skill.enabled) {
                    self.send(Command::Enable(skill.name.clone(), !skill.enabled));
                }
            });
            parts::promise(ui);
            ui.add_enabled_ui(ready, |ui| {
                ui.spacing_mut().item_spacing.y = 0.;
                for tool in manifest.tools.iter().copied() {
                    let on = !skill.denied.contains(&tool);
                    if parts::switch_row(ui, tool.name(), parts::tool_label(tool), on) {
                        self.send(Command::Permit(skill.name.clone(), tool, !on));
                    }
                }
            });
            parts::refused(ui, manifest);
        }
        if skill.versions.len() > 1 {
            self.versions(ui, skill, view);
        }
        if let Some(package) = &skill.package {
            let title = tr(
                "Text · About {} tokens per message",
                "Metin · Mesaj başına yaklaşık {} token",
            )
            .replacen("{}", &parts::count(self.tokens(package)), 1);
            parts::section(ui, &title);
            parts::texts(ui, package, &mut self.file, &mut self.text);
        }
    }

    fn actions(&mut self, ui: &mut Ui, skill: &Skill, view: &View) {
        let ready = self.free;
        ui.horizontal_wrapped(|ui| {
            if view.active.as_ref() == Some(&skill.name) {
                let stop = Button::new(tr("Remove from the chat", "Sohbetten çıkar"));
                if ui.add_enabled(ready, stop).clicked() {
                    self.send(Command::Use(None));
                }
            } else if primary(
                ui,
                tr("Use in the chat", "Sohbette kullan"),
                ready && skill.ready(),
            ) {
                self.send(Command::Use(Some(skill.name.clone())));
                self.to_chat = true;
            }
            ui.add_enabled_ui(ready, |ui| {
                ui.menu_button(tr("Update", "Güncelle"), |ui| {
                    for (pick, name) in [
                        (Pick::File, tr("From a file…", "Dosyadan…")),
                        (Pick::Folder, tr("From a folder…", "Klasörden…")),
                    ] {
                        if ui.button(name).clicked() {
                            self.send(Command::Choose(pick));
                            ui.close();
                        }
                    }
                });
                let remove = RichText::new(tr("Remove…", "Kaldır…")).color(RED);
                if ui.button(remove).clicked() {
                    self.confirm = Some(skill.name.clone());
                }
            });
        });
    }

    fn versions(&mut self, ui: &mut Ui, skill: &Skill, view: &View) {
        parts::section(ui, tr("Kept versions", "Saklanan sürümler"));
        for version in &skill.versions {
            ui.push_id(&version.digest, |ui| {
                ui.horizontal_wrapped(|ui| {
                    let name = parts::version_text(version.label.as_deref(), &version.digest);
                    ui.label(RichText::new(name).strong().color(theme().text));
                    let detail = format!(
                        "{}  ·  {}",
                        parts::day(version.added),
                        parts::source_text(&version.source)
                    );
                    parts::small(ui, detail);
                    if version.digest == skill.current {
                        ui.colored_label(CYAN, tr("Installed", "Kurulu"));
                    } else if ui
                        .add_enabled(
                            self.free,
                            Button::new(if parts::older(skill, &version.digest) {
                                tr("Go back…", "Geri dön…")
                            } else {
                                tr("Use again…", "Bu sürüme geç…")
                            }),
                        )
                        .on_hover_text(tr(
                            "First you see what changes",
                            "Önce neyin değişeceğini görürsünüz",
                        ))
                        .on_disabled_hover_text(view.obstacle())
                        .clicked()
                    {
                        self.send(Command::Compare(skill.name.clone(), version.digest.clone()));
                    }
                });
            });
        }
    }

    /// Rough size of what every message carries, counted like the context meter does.
    fn tokens(&mut self, package: &Package) -> usize {
        if self.load.0 != package.digest() {
            let prompt = chat::prompt(package);
            let files: usize = prompt.files.iter().map(|(_, text)| text.len()).sum();
            let tokens = (prompt.body.len() + files).div_ceil(3);
            self.load = (package.digest().to_owned(), tokens);
        }
        self.load.1
    }

    /// Ask before the kept versions are gone, because nothing can bring them back.
    pub(super) fn removal(&mut self, ctx: &Context, view: &View) {
        let Some(skill) = self
            .confirm
            .as_ref()
            .and_then(|name| view.skills.iter().find(|skill| skill.name == *name))
        else {
            self.confirm = None;
            return;
        };
        let frame = Frame::window(&ctx.style())
            .inner_margin(22)
            .corner_radius(12);
        let modal = Modal::new("skill_removal".into()).frame(frame);
        let response = modal.show(ctx, |ui| {
            ui.set_width((ctx.content_rect().width() - 68.).clamp(200., 380.));
            ui.spacing_mut().item_spacing.y = 10.;
            ui.spacing_mut().button_padding = vec2(12., 6.);
            let title = tr("Remove /{}?", "/{} kaldırılsın mı?").replacen("{}", &skill.name, 1);
            ui.add(Label::new(heading(ui, &title, 19.)).wrap());
            let text = if skill.versions.len() > 1 {
                tr(
                    "All {} kept versions leave this project. You cannot undo this. The file or folder you added stays where it is.",
                    "Saklanan {} sürümün tümü projeden silinir. Bu işlem geri alınamaz. Eklediğiniz dosya veya klasör yerinde kalır.",
                )
                .replacen("{}", &skill.versions.len().to_string(), 1)
            } else {
                tr(
                    "The skill leaves this project. You cannot undo this. The file or folder you added stays where it is.",
                    "Beceri projeden silinir. Bu işlem geri alınamaz. Eklediğiniz dosya veya klasör yerinde kalır.",
                )
                .to_owned()
            };
            ui.label(text);
            ui.horizontal(|ui| {
                if ui.button(tr("Cancel", "Vazgeç")).clicked() {
                    ui.close();
                }
                let remove = RichText::new(tr("Remove skill", "Beceriyi kaldır")).color(RED);
                if ui.add_enabled(self.free, Button::new(remove)).clicked() {
                    self.send(Command::Remove(skill.name.clone()));
                    self.page = Page::List;
                    ui.close();
                }
            });
        });
        if response.should_close() {
            self.confirm = None;
        }
    }
}
