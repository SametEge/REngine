//! Skills in the chat: the one in use, suggestions, and names typed after a slash.
//!
//! Everything here compares text on this computer. A suggestion only offers a button, no
//! reply of a model and no word of a draft can start a skill.

use std::{
    collections::BTreeSet,
    hash::{DefaultHasher, Hash, Hasher},
};

use egui::{Button, Checkbox, Key, Label, Modifiers, RichText, ScrollArea, TextWrapMode, Ui};
use rengine_ai::provider::chat::{Entry, Role, Used};
use rengine_skills::{Skill, chat};

use super::{Command, View, parts};
use crate::{PanelModel, Panels, controls::*};

/// Room for the line above the draft.
const HEIGHT: f32 = 32.;
/// Names offered at once while a command is typed.
const NAMES: usize = 4;
/// Commands of the chat itself, and the skills that belong to the editor.
const LOCAL: [&str; 5] = ["autocombact", "autocompact", "blender", "compact", "meshy"];

/// The one thing worth saying above the draft.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
enum Line {
    #[default]
    Nothing,
    /// This skill goes out with every message.
    Active(String),
    /// Skills that start with the typed name.
    Names(Vec<String>),
    /// The draft calls this skill.
    Called(String),
    /// The typed skill exists but is turned off.
    Off(String),
    /// Nobody knows the typed name.
    Unknown(String),
    /// Fits the words of the draft.
    Fits(String),
    /// Recommended in the last reply.
    Named(String),
}

#[derive(Default)]
pub(super) struct Hints {
    key: u64,
    line: Line,
    /// Suggestions the author has waved away in this session.
    hidden: BTreeSet<String>,
}

fn ready(view: &View) -> impl Iterator<Item = &Skill> {
    view.skills.iter().filter(|skill| skill.ready())
}

/// `/na` while the name is still being typed.
fn typed(draft: &str) -> Option<String> {
    let name = draft.trim_start().strip_prefix('/')?;
    name.chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-')
        .then(|| name.to_ascii_lowercase())
}

impl Hints {
    fn find(&self, view: &View, draft: &str, talk: &[Entry]) -> Line {
        if let Some(start) = typed(draft) {
            let names: Vec<_> = ready(view)
                .filter(|skill| skill.name.starts_with(&start))
                .map(|skill| skill.name.clone())
                .collect();
            if !names.is_empty() {
                return Line::Names(names);
            }
        }
        if let Some(command) = chat::command(draft) {
            let name = command.name.to_ascii_lowercase();
            let local = LOCAL.iter().any(|local| local.starts_with(&name));
            match view.skills.iter().find(|skill| skill.name == name) {
                Some(skill) if !skill.ready() => return Line::Off(name),
                Some(_) => return Line::Called(name),
                None if !local => return Line::Unknown(name),
                None => {}
            }
        }
        if let Some(name) = &view.active {
            return Line::Active(name.clone());
        }
        let open = |name: &&str| !self.hidden.contains(*name);
        let offered = ready(view).filter_map(|skill| {
            let manifest = skill.manifest()?;
            Some((skill.name.as_str(), manifest.description.as_str()))
        });
        if let Some(name) = chat::suggest(draft, offered).filter(open) {
            return Line::Fits(name.to_owned());
        }
        let reply = talk
            .iter()
            .rev()
            .find(|entry| entry.role == Role::Assistant)
            .map_or("", |entry| entry.text.as_str());
        let names = ready(view).map(|skill| skill.name.as_str());
        chat::mentioned(reply, names)
            .filter(open)
            .map_or(Line::Nothing, |name| Line::Named(name.to_owned()))
    }

    /// Compare words only when a word has changed.
    fn refresh(&mut self, view: &View, draft: &str, talk: &[Entry]) {
        let mut hasher = DefaultHasher::new();
        for skill in &view.skills {
            (&skill.name, &skill.current, skill.ready()).hash(&mut hasher);
        }
        (&view.active, draft, talk.len()).hash(&mut hasher);
        talk.last().map(|entry| &entry.text).hash(&mut hasher);
        self.hidden.len().hash(&mut hasher);
        let key = hasher.finish();
        if self.key != key {
            self.key = key;
            self.line = self.find(view, draft, talk);
        }
    }
}

/// Skill whose instructions went out with a message, in the header of that message.
pub(crate) fn used(ui: &mut Ui, used: &Used) {
    let version = parts::version_text(used.version.as_deref(), &used.digest);
    let text = RichText::new(format!("/{} {version}", used.name))
        .size(12.)
        .color(theme().dim);
    ui.add(Label::new(text).truncate())
        .on_hover_text(tr("Skill of this message", "Bu mesajın becerisi"));
}

impl Panels {
    /// Height of the line above the draft, zero while there is nothing to say.
    pub(crate) fn skill_line_height(&mut self, model: &PanelModel<'_>) -> f32 {
        let view = &model.home.skills;
        if view.skills.is_empty() && view.active.is_none() && !self.draft.starts_with('/') {
            self.skills.hints.line = Line::Nothing;
            self.skills.hints.key = 0;
            return 0.;
        }
        let talk = &model.assistant.chat;
        self.skills.hints.refresh(view, &self.draft, talk);
        if self.skills.hints.line == Line::Nothing {
            0.
        } else {
            HEIGHT
        }
    }

    pub(crate) fn skill_line(&mut self, ui: &mut Ui, view: &View) {
        let line = self.skills.hints.line.clone();
        let free = view.ready();
        // A name can have 64 characters, more than a narrow chat has room for.
        ui.style_mut().wrap_mode = Some(TextWrapMode::Truncate);
        ui.horizontal_centered(|ui| {
            let word = |ui: &mut Ui, text: &str| {
                let text = RichText::new(text).size(parts::SMALL).color(theme().mid);
                ui.add(Label::new(text).truncate());
            };
            let name = |name: &str| RichText::new(format!("/{name}")).color(VIOLET);
            match &line {
                Line::Nothing => {}
                Line::Active(skill) => {
                    let chip = RichText::new(format!("/{skill}  ×")).color(VIOLET);
                    if ui
                        .add_enabled(free, Button::new(chip))
                        .on_hover_text(tr("Remove from the chat", "Sohbetten çıkar"))
                        .on_disabled_hover_text(view.obstacle())
                        .clicked()
                    {
                        self.skills.send(Command::Use(None));
                    }
                    word(ui, tr("guides every message", "her mesaja yol gösteriyor"));
                }
                Line::Names(names) => {
                    for skill in names.iter().take(NAMES) {
                        if ui.available_width() < 70. {
                            break;
                        }
                        let about = view
                            .skills
                            .iter()
                            .find(|other| other.name == *skill)
                            .and_then(Skill::manifest)
                            .map_or("", |manifest| manifest.description.as_str());
                        if ui.button(name(skill)).on_hover_text(about).clicked() {
                            self.complete(ui, skill);
                        }
                    }
                    word(ui, tr("Tab completes the name", "Tab adı tamamlar"));
                }
                Line::Called(skill) => {
                    ui.add(Label::new(name(skill)));
                    word(
                        ui,
                        tr(
                            "guides this message and the next ones",
                            "bu mesaja ve sonrakilere yol gösterir",
                        ),
                    );
                }
                Line::Off(skill) | Line::Unknown(skill) => {
                    if ui.button(tr("Skills…", "Beceriler…")).clicked() {
                        self.open_skills();
                    }
                    let text = if matches!(line, Line::Off(_)) {
                        tr("/{} is turned off.", "/{} kapalı.")
                    } else {
                        tr("No skill is called /{}.", "/{} adında bir beceri yok.")
                    };
                    word(ui, &text.replacen("{}", skill, 1));
                }
                Line::Fits(skill) | Line::Named(skill) => {
                    if ui
                        .add_enabled(free, Button::new(name(skill)))
                        .on_hover_text(tr(
                            "Use this skill for the next messages",
                            "Sonraki mesajlarda bu beceriyi kullan",
                        ))
                        .on_disabled_hover_text(view.obstacle())
                        .clicked()
                    {
                        self.skills.send(Command::Use(Some(skill.clone())));
                    }
                    if ui
                        .button("×")
                        .on_hover_text(tr("Do not suggest it again now", "Şimdilik önerme"))
                        .clicked()
                    {
                        self.skills.hints.hidden.insert(skill.clone());
                    }
                    word(
                        ui,
                        if matches!(line, Line::Fits(_)) {
                            tr("may help with this message", "bu mesaja uygun olabilir")
                        } else {
                            tr("was suggested in the reply", "yanıtta önerildi")
                        },
                    );
                }
            }
        });
    }

    /// The draft names a skill and nothing else. Sending it only brings the skill in. While
    /// that is not possible, the runtime answers the message with the reason.
    pub(crate) fn typed_skill(&self, view: &View) -> Option<String> {
        let command = chat::command(&self.draft).filter(|c| c.request.is_empty())?;
        let name = command.name.to_ascii_lowercase();
        let known = view.ready() && ready(view).any(|skill| skill.name == name);
        known.then_some(name)
    }

    /// Bring a skill into the chat, for a draft that only names it.
    pub(crate) fn use_skill(&mut self, name: String) {
        self.skills.send(Command::Use(Some(name)));
    }

    /// Tab writes the first offered name. Returns whether the draft waits for that key, so
    /// that it does not move the focus instead.
    pub(crate) fn complete_skill(&mut self, ui: &Ui, focused: bool) -> bool {
        let Line::Names(names) = &self.skills.hints.line else {
            return false;
        };
        if focused
            && let Some(name) = names.first().cloned()
            && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Tab))
        {
            self.complete(ui, &name);
        }
        true
    }

    fn complete(&mut self, ui: &Ui, name: &str) {
        self.draft = format!("/{name} ");
        // Continue after the name, where the request belongs.
        let id = egui::Id::new("chat-prompt");
        let end = egui::text::CCursor::new(self.draft.chars().count());
        let mut state = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
        let range = egui::text::CCursorRange::one(end);
        state.cursor.set_char_range(Some(range));
        state.store(ui.ctx(), id);
        self.focus_draft();
    }

    /// The skills of the project in the menu of the chat.
    pub(crate) fn skill_menu(&mut self, ui: &mut Ui, view: &View) {
        if ready(view).next().is_some() {
            let free = view.ready();
            ui.weak(tr("Use in this chat", "Bu sohbette kullan"));
            ScrollArea::vertical()
                .id_salt("skill-menu")
                .max_height(200.)
                .show(ui, |ui| {
                    for skill in ready(view) {
                        let mut on = view.active.as_ref() == Some(&skill.name);
                        let about = skill
                            .manifest()
                            .map_or("", |manifest| manifest.description.as_str());
                        let check = Checkbox::new(&mut on, format!("/{}", skill.name));
                        if crate::controls::hollow(ui, 3, |ui| ui.add_enabled(free, check))
                            .on_hover_text(about)
                            .on_disabled_hover_text(view.obstacle())
                            .changed()
                        {
                            self.skills
                                .send(Command::Use(on.then(|| skill.name.clone())));
                            ui.close();
                        }
                    }
                });
        }
        let name = if view.skills.is_empty() {
            tr("Add a skill…", "Beceri ekle…")
        } else {
            tr("Manage skills…", "Becerileri yönet…")
        };
        if ui.button(name).clicked() {
            self.open_skills();
            ui.close();
        }
        ui.separator();
    }
}
