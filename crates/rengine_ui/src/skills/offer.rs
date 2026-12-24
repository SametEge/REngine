//! A checked package before the decision. Everything on this page is only read.

use std::collections::BTreeSet;

use egui::{Button, Label, RichText, Ui};
use rengine_skills::Skill;

use super::{Command, Offer, Page, State, Step, View, parts};
use crate::{
    assistant::{heading, primary},
    controls::*,
};

impl Offer {
    /// The installed skill that the approval would change.
    fn installed<'a>(&self, view: &'a View) -> Option<&'a Skill> {
        let name = &self.candidate.package.manifest().name;
        view.skills.iter().find(|skill| skill.name == *name)
    }

    /// Question at the top and the button that answers it.
    pub(super) fn wording(&self, view: &View) -> (&'static str, &'static str) {
        let older = self
            .installed(view)
            .is_some_and(|skill| parts::older(skill, self.candidate.package.digest()));
        match self.step {
            Step::Install => (
                tr("Add this skill?", "Bu beceri eklensin mi?"),
                tr("Add skill", "Beceriyi ekle"),
            ),
            Step::Update => (
                tr("Update this skill?", "Bu beceri güncellensin mi?"),
                tr("Update skill", "Beceriyi güncelle"),
            ),
            Step::Replace => (
                tr(
                    "Replace the installed skill?",
                    "Kurulu beceri değiştirilsin mi?",
                ),
                tr("Replace skill", "Beceriyi değiştir"),
            ),
            Step::Back if older => (
                tr("Go back to this version?", "Bu sürüme dönülsün mü?"),
                tr("Go back to this version", "Bu sürüme dön"),
            ),
            Step::Back => (
                tr("Use this version again?", "Bu sürüme yeniden geçilsin mi?"),
                tr("Use this version", "Bu sürüme geç"),
            ),
            Step::Same => (tr("Already installed", "Zaten kurulu"), ""),
        }
    }
}

/// Nothing gained and nothing switched off.
static NONE: BTreeSet<rengine_skills::Tool> = BTreeSet::new();

impl State {
    pub(super) fn offer(&mut self, ui: &mut Ui, offer: &Offer, view: &View) {
        let candidate = &offer.candidate;
        let package = &candidate.package;
        let manifest = package.manifest();
        let installed = offer.installed(view);

        let name = format!("/{}", manifest.name);
        ui.add(Label::new(heading(ui, &name, 19.)).wrap());
        ui.add(Label::new(&manifest.description).wrap());

        let version = parts::version_text(manifest.version.as_deref(), package.digest());
        let before = installed.filter(|_| offer.step != Step::Same).map(|skill| {
            let label = skill.version().and_then(|version| version.label.as_deref());
            parts::version_text(label, &skill.current)
        });
        let mut facts = vec![
            (
                tr("Version", "Sürüm"),
                match before {
                    Some(before) => format!("{before} › {version}"),
                    None => version,
                },
            ),
            (
                tr("Source", "Kaynak"),
                parts::source_text(&candidate.source),
            ),
        ];
        if offer.step == Step::Back
            && let Some(kept) = installed
                .and_then(|skill| skill.versions.iter().find(|v| v.digest == package.digest()))
        {
            facts.push((tr("Added", "Eklenme"), parts::day(kept.added)));
        }
        facts.extend(parts::claims(manifest));
        parts::facts(ui, &facts);

        if offer.step == Step::Replace {
            let author = installed
                .and_then(Skill::manifest)
                .and_then(|manifest| manifest.author.as_deref())
                .unwrap_or_default();
            let text = tr(
                "The installed skill of this name is by {}. It may be a different skill that loses its place. You can go back later.",
                "Bu addaki kurulu becerinin yazarı {}. Yerini kaybedecek başka bir beceri olabilir. Sonra geri dönebilirsiniz.",
            );
            parts::banner(ui, &text.replacen("{}", author, 1), parts::Tone::Failed);
        }
        if !candidate.warnings.is_empty() {
            parts::section(ui, tr("Worth a look", "Dikkat edilecekler"));
            parts::warnings(ui, &candidate.warnings);
        }

        parts::promise(ui);
        let gained = offer.diff.as_ref().map_or(&NONE, |diff| &diff.gained);
        let denied = installed.map_or(&NONE, |skill| &skill.denied);
        parts::requests(ui, manifest, gained, denied);

        if let Some(diff) = &offer.diff
            && offer.step != Step::Same
        {
            let (added, removed) = parts::totals(diff);
            let title = format!(
                "{} · +{} −{}",
                tr("What changes", "Neler değişiyor"),
                parts::count(added),
                parts::count(removed)
            );
            parts::section(ui, &title);
            if !diff.lost.is_empty() {
                let names: Vec<_> = diff.lost.iter().map(|&t| parts::tool_label(t)).collect();
                let text = tr("No longer asks for: {}", "Artık istemiyor: {}");
                parts::small(ui, text.replacen("{}", &names.join(", "), 1));
            }
            let key = format!(
                "{}>{}",
                offer.seen.as_deref().unwrap_or(""),
                package.digest()
            );
            parts::changes(ui, &key, diff, &mut self.diff);
        }

        if !candidate.left_out.is_empty() {
            let title = tr("Not installed · {}", "Kurulmayacak dosyalar · {}");
            let count = parts::count(candidate.left_out.len());
            parts::section(ui, &title.replacen("{}", &count, 1));
            parts::left_out(ui, &candidate.left_out);
        }

        let texts = package.files().len();
        let title = if texts > 1 {
            tr("Full text · {} files", "Metnin tamamı · {} dosya").replacen(
                "{}",
                &parts::count(texts),
                1,
            )
        } else {
            tr("Full text", "Metnin tamamı").to_owned()
        };
        parts::section(ui, &title);
        parts::texts(ui, package, &mut self.file, &mut self.text);
    }

    /// The decision stays in place while the page above scrolls. It is made once: both
    /// buttons rest as soon as the runtime works on it.
    pub(super) fn decision(&mut self, ui: &mut Ui, offer: &Offer, view: &View) {
        let manifest = offer.candidate.package.manifest();
        let (_, action) = offer.wording(view);
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            if offer.step != Step::Same && primary(ui, action, view.ready()) {
                let digest = offer.candidate.package.digest().to_owned();
                self.send(Command::Approve(digest));
                self.page = Page::Details(manifest.name.clone());
            }
            let leave = if offer.step == Step::Same {
                tr("Close preview", "Önizlemeyi kapat")
            } else {
                tr("Cancel", "Vazgeç")
            };
            if ui
                .add_enabled(view.busy.is_none(), Button::new(leave))
                .clicked()
            {
                self.send(Command::Dismiss);
            }
            let note = match offer.step {
                Step::Same => tr(
                    "This exact version is installed.",
                    "Bu sürümün aynısı kurulu.",
                ),
                Step::Install => tr("Nothing is installed yet.", "Henüz hiçbir şey kurulmadı."),
                Step::Update | Step::Replace | Step::Back => tr(
                    "The installed version stays until you decide.",
                    "Siz karar verene kadar kurulu sürüm kalır.",
                ),
            };
            // Next to the buttons only if it does not break there.
            if ui.available_size_before_wrap().x < 270. {
                ui.end_row();
            }
            ui.label(RichText::new(note).size(parts::SMALL).color(theme().mid));
        });
    }
}
