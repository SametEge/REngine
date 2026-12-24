//! Skills of the open project: what the runtime shows and what the author decides.
//!
//! The runtime fills [`View`] and carries out at most one [`Command`] after each pass.
//! Reading a package installs nothing. Only [`Command::Approve`] stores a version, and it
//! names exactly the one that was on the screen.

use std::{borrow::Cow, collections::VecDeque};

use egui::{Align, FontId, Layout, Rect, ScrollArea, Sense, TextStyle, Ui, UiBuilder, pos2, vec2};
use rengine_skills::{Candidate, Change, Skill, Tool, diff::Diff};

use crate::{Notice, PanelModel, Panels, controls::*, panels::Dialog};

mod chat;
mod details;
mod list;
mod offer;
mod parts;
#[cfg(test)]
mod tests;

pub(crate) use chat::used;
pub(crate) use list::settings_row;

/// Read-only values for the skill window and the chat.
#[derive(Default)]
pub struct View {
    /// Installed skills by name.
    pub skills: Vec<Skill>,
    /// A checked package that waits for the author.
    pub offer: Option<Offer>,
    /// Work on a thread. The window offers no other change until it is done.
    pub busy: Option<Busy>,
    /// Outcome of the last command, in English. Replaced or cleared by the next one.
    pub notice: Option<Notice>,
    /// Why skills cannot be added or changed now, in English. None while they can.
    pub blocked: Option<&'static str>,
    /// Skill whose instructions go out with the next messages.
    pub active: Option<String>,
}

impl View {
    /// Whether the author can change something now.
    fn ready(&self) -> bool {
        self.busy.is_none() && self.blocked.is_none()
    }

    /// Why not, for a control that is turned off.
    fn obstacle(&self) -> Cow<'_, str> {
        match self.blocked {
            Some(reason) => crate::locale::feedback(reason),
            None => tr(
                "Wait until the current step is done.",
                "Süren adımın bitmesini bekleyin.",
            )
            .into(),
        }
    }
}

/// Work that has not finished yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Busy {
    /// The system dialog is open and has its own cancel button.
    Choosing,
    /// A package is read and checked. [`Command::Dismiss`] stops it.
    Checking,
    /// The stored skills change.
    Saving,
}

/// A package and what approving it would do. Nothing of it is stored yet.
pub struct Offer {
    /// Checked texts, their source and what stays behind. A kept version has no files
    /// left behind.
    pub candidate: Candidate,
    /// Effect of the approval.
    pub step: Step,
    /// Digest of the installed version this was compared with, for the store.
    pub seen: Option<String>,
    /// Changes against the installed version. None for a new skill.
    pub diff: Option<Diff>,
}

/// Effect of approving an offer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Add a skill the project does not have.
    Install,
    /// Replace the installed version.
    Update,
    /// Replace an installed skill of the same name by another author.
    Replace,
    /// Make a kept version the current one again.
    Back,
    /// This version is installed already, there is nothing to approve.
    Same,
}

impl From<Change> for Step {
    fn from(change: Change) -> Self {
        match change {
            Change::Install => Self::Install,
            Change::Update => Self::Update,
            Change::Replace => Self::Replace,
            Change::Same => Self::Same,
        }
    }
}

/// What the system dialog should ask for. Windows cannot offer both in one dialog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    /// A `SKILL.md` or a ZIP archive.
    File,
    /// The folder of a skill.
    Folder,
}

/// One decision of the author.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    /// Choose a package in the system dialog and check it.
    Choose(Pick),
    /// Offer going back to a kept version: skill name and digest.
    Compare(String, String),
    /// Carry out the offer with this digest. Another digest is stale and must be refused.
    Approve(String),
    /// Forget the offer, or stop the running check.
    Dismiss,
    /// Offer a skill in the chat, or stop offering it.
    Enable(String, bool),
    /// Switch a permission that the skill asks for on or off.
    Permit(String, Tool, bool),
    /// Remove a skill with all kept versions. The author has confirmed this.
    Remove(String),
    /// Send the instructions of this skill with the next messages, or of none.
    Use(Option<String>),
}

/// Content of the window while no offer waits for a decision.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
enum Page {
    #[default]
    List,
    /// One installed skill, by name.
    Details(String),
}

/// Local state of the window and of the line above the draft. It ends with the project.
#[derive(Default)]
pub(crate) struct State {
    /// Decisions in the order they were made.
    commands: VecDeque<Command>,
    /// The runtime saves one decision and accepts no other.
    saving: bool,
    page: Page,
    search: String,
    /// Skill whose removal waits for the confirmation.
    confirm: Option<String>,
    /// Text that the author reads, by path in the package.
    file: Option<String>,
    text: parts::Sheet,
    diff: parts::Sheet,
    /// Digest and rough size of the text in a message.
    load: (String, usize),
    /// Leave the window and write the message.
    to_chat: bool,
    /// Drop target of the last pass.
    area: Option<Rect>,
    /// Height of the outcome and the decision in the last pass.
    below: f32,
    /// Running work and when it began.
    work: Option<(Busy, f64)>,
    now: f64,
    /// The author can change something now.
    free: bool,
    hints: chat::Hints,
}

impl State {
    /// A new pass begins. The next decision waits for a running save, so that a second click
    /// right after the first is not lost.
    pub(crate) fn begin(&mut self, view: &View) {
        self.saving = view.busy == Some(Busy::Saving);
    }

    fn send(&mut self, command: Command) {
        self.commands.push_back(command);
    }

    fn open(&mut self, page: Page) {
        self.page = page;
        self.file = None;
        self.confirm = None;
    }

    /// The window closes. An offer that nobody can see must not wait any longer, and an old
    /// outcome says nothing about the next visit.
    pub(crate) fn leave(&mut self, view: &View) {
        self.confirm = None;
        if view.offer.is_some() || view.busy == Some(Busy::Checking) || view.notice.is_some() {
            self.send(Command::Dismiss);
        }
    }
}

impl Panels {
    /// Consume one decision about a skill after layout. None while a change is being saved.
    pub fn take_skill_command(&mut self) -> Option<Command> {
        if self.skills.saving {
            return None;
        }
        self.skills.commands.pop_front()
    }

    /// Show the skill window, for a package that was dropped somewhere else.
    pub fn open_skills(&mut self) {
        self.skills.open(Page::List);
        self.dialog = Some(Dialog::Skills);
    }

    /// Where the open skill window accepts a dropped package. None while it is closed.
    pub fn skill_drop(&self) -> Option<Rect> {
        matches!(self.dialog, Some(Dialog::Skills))
            .then_some(self.skills.area)
            .flatten()
    }

    pub(crate) fn skills_contents(&mut self, ui: &mut Ui, model: &PanelModel<'_>) {
        let view = &model.home.skills;
        crate::hub::typography(ui);
        for style in [TextStyle::Body, TextStyle::Button] {
            ui.style_mut()
                .text_styles
                .insert(style, FontId::proportional(15.));
        }
        ui.visuals_mut().weak_text_color = Some(theme().mid);
        ui.spacing_mut().scroll.dormant_handle_opacity = 0.65;
        ui.spacing_mut().button_padding = vec2(12., 6.);
        ui.spacing_mut().interact_size.y = 32.;
        ui.spacing_mut().item_spacing = vec2(9., 8.);

        let state = &mut self.skills;
        state.follow(ui, view);
        let skill = match &state.page {
            Page::Details(name) => view.skills.iter().find(|skill| skill.name == *name),
            Page::List => None,
        };
        // The size does not follow the content, so an outcome never moves the page away from
        // the pointer. 44 is the frame, the rest keeps the edge of the editor visible.
        let screen = ui.ctx().content_rect().size();
        let empty = view.skills.is_empty() && view.offer.is_none();
        let size = vec2(
            (screen.x - 68.).clamp(230., 780.),
            (screen.y - 76.).clamp(180., if empty { 440. } else { 600. }),
        );
        let (all, _) = ui.allocate_exact_size(size, Sense::hover());
        state.area = Some(all.expand(22.));

        let mut top = part(ui, "skills-top", all);
        state.header(&mut top, view, skill);
        let start = top.min_rect().bottom() + GAP;
        // The last pass has measured the texts at the bottom.
        let ending = view.offer.is_some() || view.notice.is_some() || state.slow(view).is_some();
        let end = all.bottom() - if ending { state.below.max(46.) } else { 0. };
        let middle = Rect::from_min_max(pos2(all.left(), start), pos2(all.right(), end.max(start)));
        let mut page = part(ui, "skills-page", middle);
        page.set_clip_rect(middle.intersect(ui.clip_rect()));
        let salt = match (&view.offer, skill) {
            (Some(offer), _) => offer.candidate.package.digest(),
            (None, Some(skill)) => &skill.name,
            (None, None) => "",
        };
        let mut exit = None;
        ScrollArea::vertical()
            .id_salt(("skills", salt))
            .auto_shrink([false; 2])
            .show(&mut page, |ui| {
                ui.set_width(ui.available_width() - 10.);
                match (&view.offer, skill) {
                    (Some(offer), _) => state.offer(ui, offer, view),
                    (None, Some(skill)) => state.details(ui, skill, view),
                    (None, None) => exit = state.list(ui, view, model.assistant),
                }
            });
        if ending {
            let rest = Rect::from_min_max(pos2(all.left(), end + GAP), all.max);
            let mut bottom = part(ui, "skills-bottom", rest);
            state.outcome(&mut bottom, view);
            if let Some(offer) = &view.offer {
                state.decision(&mut bottom, offer, view);
            }
            let below = bottom.min_rect().height() + GAP;
            if (state.below - below).abs() > 0.5 {
                state.below = below;
                ui.ctx().request_repaint();
            }
        }
        state.removal(ui.ctx(), view);
        if std::mem::take(&mut state.to_chat) {
            self.focus_draft();
            ui.close();
        }
        let Some(exit) = exit else {
            return;
        };
        self.skills.leave(view);
        match exit {
            list::Exit::Settings => self.open_tool_settings(model.assistant),
            list::Exit::Meshy => self.open_tool(ui.ctx(), true),
            list::Exit::Blender => self.open_tool(ui.ctx(), false),
        }
    }
}

/// Space between the header, the page and the outcome.
const GAP: f32 = 8.;
/// A switch is saved within a few passes. Only longer work is worth a word.
const BRIEF: f64 = 0.3;

fn part(ui: &mut Ui, id: &str, area: Rect) -> Ui {
    ui.new_child(
        UiBuilder::new()
            .id_salt(id)
            .max_rect(area)
            .layout(Layout::top_down(Align::Min)),
    )
}

impl State {
    /// Follow the runtime before anything is drawn.
    fn follow(&mut self, ui: &Ui, view: &View) {
        // A skill can disappear in another window or by a failed installation.
        if let Page::Details(name) = &self.page
            && view.busy.is_none()
            && view.offer.is_none()
            && !view.skills.iter().any(|skill| skill.name == *name)
        {
            self.page = Page::List;
        }
        let now = ui.input(|i| i.time);
        self.work = view.busy.map(|busy| match self.work {
            Some((before, since)) if before == busy => (busy, since),
            _ => (busy, now),
        });
        self.now = now;
        self.free = view.blocked.is_none() && self.slow(view).is_none();
    }

    /// Running work that the author should know about.
    fn slow(&self, view: &View) -> Option<Busy> {
        let busy = view.busy?;
        let brief =
            busy == Busy::Saving && self.work.is_some_and(|(_, since)| self.now - since < BRIEF);
        (!brief).then_some(busy)
    }

    fn header(&mut self, ui: &mut Ui, view: &View, skill: Option<&Skill>) {
        let r = row(ui, 32.);
        let mut left = r.left_center();
        let title: Cow<'_, str> = match (&view.offer, skill) {
            (Some(offer), _) => offer.wording(view).0.into(),
            (None, Some(skill)) => {
                let arrow = Rect::from_center_size(left + vec2(16., 0.), vec2(32., 32.));
                if parts::back(ui, arrow) {
                    self.open(Page::List);
                }
                left.x += 42.;
                format!("/{}", skill.name).into()
            }
            (None, None) => tr("Skills", "Beceriler").into(),
        };
        let size = if r.width() < 330. { 19. } else { 23. };
        let font = FontId::new(size, TextStyle::Heading.resolve(ui.style()).family);
        let room = r.right() - 42. - left.x;
        parts::clipped_in(ui, left, room, &title, font, theme().text);
        let close = Rect::from_center_size(r.right_center() - vec2(16., 0.), vec2(32., 32.));
        if button(ui, close, "dismiss", Icon::Close, "", false)
            .on_hover_text(tr("Close (Esc)", "Kapat (Esc)"))
            .clicked()
        {
            ui.close();
        }
        if view.offer.is_none() && skill.is_none() {
            parts::small(
                ui,
                tr(
                    "A skill is text that guides the chat in REngine. It cannot run programs, go online or see passwords.",
                    "Beceri, REngine sohbetine yol gösteren bir metindir. Program çalıştıramaz, internete çıkamaz, parolaları göremez.",
                ),
            );
        }
        if let Some(reason) = view.blocked {
            let text = crate::locale::feedback(reason);
            parts::banner(ui, &text, parts::Tone::Note);
        }
    }

    /// Running work, or how the last step ended.
    fn outcome(&mut self, ui: &mut Ui, view: &View) {
        let Some(busy) = self.slow(view) else {
            if let Some(notice) = &view.notice {
                let tone = if notice.failed {
                    parts::Tone::Failed
                } else {
                    parts::Tone::Done
                };
                parts::banner(ui, &crate::locale::feedback(&notice.text), tone);
            }
            return;
        };
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(match busy {
                Busy::Choosing => tr(
                    "Choose the skill in the system window.",
                    "Beceriyi sistem penceresinden seçin.",
                ),
                Busy::Checking => tr("Checking the skill…", "Beceri inceleniyor…"),
                Busy::Saving => tr("Saving…", "Kaydediliyor…"),
            });
            if busy == Busy::Checking && ui.button(tr("Stop", "Durdur")).clicked() {
                self.send(Command::Dismiss);
            }
        });
    }
}
