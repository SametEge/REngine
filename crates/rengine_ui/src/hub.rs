//! Local project navigation. The runtime owns all scene files and transitions.
mod center;
pub(crate) use center::typography;

use crate::{
    PanelModel, Panels,
    controls::*,
    panels::{Dialog, PanelOutput},
};
use egui::{Align, Button, Color32, Frame, Label, Layout, RichText, ScrollArea, Sense, Ui, vec2};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use uuid::Uuid;

/// The only persistent information stored for a recent project.
#[derive(Clone, Serialize, Deserialize)]
pub struct Recent {
    /// Stable identity across directory moves.
    pub id: Uuid,
    /// Project title.
    pub name: String,
    /// Absolute directory containing scene.json.
    pub folder: PathBuf,
    /// UTC seconds.
    pub opened: i64,
    /// Calculated from local storage when the center opens.
    #[serde(skip)]
    pub missing: bool,
}
/// Local workspace screen.
#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    /// Existing editing workspace.
    #[default]
    Editor,
    /// First-run guide and optional connections.
    Welcome,
    /// Recent documents, open or create.
    Center,
    /// Wait for an explicit decision before leaving.
    Confirm,
}
/// New-project content.
#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub enum Template {
    /// Empty scene.
    Empty,
    /// A real local game with an adjustable number of pickups.
    #[default]
    Course,
    /// Original example.
    Pine,
}
/// Single-shot project command.
pub enum Command {
    /// Complete onboarding locally.
    Continue,
    /// Create in a new subdirectory.
    Create(String, PathBuf, Template, u8),
    /// Load a document. Relocation requires a matching ID.
    Open(PathBuf, Option<Uuid>),
    /// Forget a shortcut only.
    Remove(Uuid),
    /// Save the committed project.
    Save,
    /// Go back to the center.
    Center,
    /// Save or discard and leave.
    Leave(bool),
    /// Keep editing.
    Cancel,
}
/// State of a running pickup game.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Score {
    /// Points collected so far.
    pub points: u32,
    /// Points available in the scene.
    pub goal: u32,
    /// The scene has a finish to reach.
    pub finish: bool,
    /// The player reached the finish with every point.
    pub won: bool,
}
/// Read-only values for workspace UI.
#[derive(Default)]
pub struct View {
    /// Pose during Play or a drag in the viewport, only for the matching selection.
    pub live_pose: Option<(rengine_core::EntityUid, rengine_core::Transform)>,
    /// Bytes read as a percentage, followed by decode.
    pub progress: u8,
    /// Locally attached resource.
    pub attachment: Option<rengine_core::EntityUid>,
    /// Preview icons.
    pub thumbs: std::collections::BTreeMap<rengine_core::EntityUid, egui::ColorImage>,
    /// Import work in progress.
    pub importing: bool,
    /// The system file dialog is open and has its own cancel button.
    pub choosing: bool,
    /// Dropped files waiting for the current import.
    pub waiting: usize,
    /// Current manipulator, space and snapping.
    pub tools: (u8, bool, bool),
    /// Free camera control.
    pub fly: bool,
    /// Graphics card, quality and measured numbers.
    pub graphics: crate::graphics::View,
    /// Other selected nodes.
    pub extra: std::collections::BTreeSet<rengine_core::EntityUid>,
    /// Current surface.
    pub screen: Screen,
    /// Scene title.
    pub title: String,
    /// Initial parent folder.
    pub parent: PathBuf,
    /// Latest projects first.
    pub recent: Vec<Recent>,
    /// Outstanding local scene edits.
    pub dirty: bool,
    /// File operation feedback.
    pub notice: Option<String>,
    /// Missing mesh IDs, also shown as red placeholders.
    pub missing: Vec<rengine_core::EntityUid>,
    /// Live score of a scene with a player.
    pub score: Option<Score>,
    /// Checks and results of the game export.
    pub export: crate::export::View,
    /// Skills of this project.
    pub skills: crate::skills::View,
    /// External AI programs.
    pub connect: crate::connect::View,
    /// Shared editing.
    pub room: crate::room::View,
}
impl View {
    /// Normalized title including the original in-memory example.
    pub fn name(&self) -> &str {
        if self.title.is_empty() {
            "Pine Ridge"
        } else {
            &self.title
        }
    }
}

impl State {
    pub(crate) fn template_art(&mut self, ctx: &egui::Context) -> Option<&egui::TextureHandle> {
        if self.artwork.is_none() || ctx.cumulative_pass_nr() == 0 {
            self.artwork = center::artwork(ctx);
        }
        self.artwork.as_ref()
    }
}

/// Only view state. File operations are handled outside the egui pass.
#[derive(Default)]
pub(crate) struct State {
    tab: Option<Page>,
    form: Form,
    open: Location,
    search: String,
    artwork: Option<egui::TextureHandle>,
    pub(crate) project_title: String,
    project: Uuid,
    drafts: std::collections::BTreeMap<Uuid, (String, Vec<String>)>,
}
#[derive(Clone, Copy, PartialEq)]
enum Page {
    Guide,
    Recent,
    New,
    Open(Option<Uuid>),
}
#[derive(Default)]
struct Form {
    name: String,
    /// The last name that REngine has proposed.
    proposed: String,
    location: Location,
    template: Template,
    count: u8,
}

#[derive(Default)]
struct Location {
    folder: String,
    browser: Option<Vec<PathBuf>>,
    #[cfg(windows)]
    drives: Vec<char>,
}

fn first_page(home: &View) -> Page {
    if home.recent.is_empty() {
        Page::New
    } else {
        Page::Recent
    }
}

fn card() -> Frame {
    Frame::new()
        .fill(theme().panel)
        .stroke((1., theme().border))
        .corner_radius(12)
        .inner_margin(16)
}

impl Panels {
    /// Consume the navigation intent once after layout.
    pub fn take_project_command(&mut self) -> Option<Command> {
        self.file_request.take()
    }
    /// Reset selection UI and isolate unsent drafts when a document changes.
    pub fn switch_workspace(&mut self, id: Uuid) {
        self.hub.drafts.insert(
            self.hub.project,
            (
                std::mem::take(&mut self.draft),
                std::mem::take(&mut self.drafts),
            ),
        );
        (self.draft, self.drafts) = self.hub.drafts.remove(&id).unwrap_or_default();
        self.hub.project = id;
        self.hub.tab = Some(Page::Recent);
        self.hub.form = Form::default();
        self.hub.open = Location::default();
        self.hub.search.clear();
        self.dialog = None;
        self.previous = None;
        self.filter.clear();
        self.asset_filter.clear();
        self.thumbnails.clear();
        self.expanded.clear();
        self.preview.clear();
        self.ai = Default::default();
        self.export = Default::default();
        self.skills = Default::default();
        self.room.reset();
    }

    /// Lead to the place where a project is opened or created.
    pub(crate) fn choose_project(&mut self, home: &View) {
        self.hub.tab = Some(first_page(home));
        match home.screen {
            Screen::Welcome => self.file_request = Some(Command::Continue),
            Screen::Editor => self.file_request = Some(Command::Center),
            Screen::Center | Screen::Confirm => {}
        }
    }

    pub(crate) fn connections(&mut self, ui: &mut Ui, model: &PanelModel<'_>) {
        let v = model.assistant;
        let guide = model.home.screen != Screen::Editor;
        let ready = !v.busy && v.review.is_none();
        let active = v
            .accounts
            .selected()
            .map(|p| format!("{} · {}", p.name, p.model))
            .or_else(|| {
                v.active
                    .as_ref()
                    .map(|(p, m)| format!("{} · {m}", p.label()))
            })
            .or_else(|| {
                (!v.accounts.rows.is_empty()).then(|| {
                    format!(
                        "{} · {}",
                        v.accounts.rows.len(),
                        tr(
                            "Saved profiles · Select one",
                            "Kayıtlı profil · Seçim bekliyor"
                        )
                    )
                })
            });
        let programs = crate::connect::summary(&model.home.connect);
        let untouched = v.accounts.rows.is_empty()
            && v.active.is_none()
            && v.meshy.is_none()
            && programs.is_none();
        let cards = [
            (
                tr("AI chat", "YZ sohbeti"),
                if guide {
                    tr("Chat inside REngine.", "REngine içinde sohbet edin.")
                } else {
                    tr(
                        "Ask about the scene and review proposed changes.",
                        "Sahnenizle ilgili soru sorun veya bir değişiklik isteyin. Öneriyi inceleyip uygulayın.",
                    )
                },
                tr(
                    "ChatGPT (Codex) and OpenRouter use your browser. Claude, OpenAI API and Gemini use API keys.",
                    "ChatGPT (Codex) ve OpenRouter tarayıcıdan açılır. Claude, OpenAI API ve Gemini anahtar kullanır.",
                ),
                active,
                if v.active.is_some() || !v.accounts.rows.is_empty() {
                    tr("Manage accounts", "Hesapları yönet")
                } else {
                    tr("Connect AI account", "AI hesabı bağla")
                },
                Icon::Spark,
            ),
            (
                tr("AI programs", "YZ programları"),
                if guide {
                    "Claude Code, Codex, Cursor, Antigravity"
                } else {
                    tr(
                        "Work in the open project from Claude Code, Codex, Cursor or Antigravity.",
                        "Açık projede kendi Claude Code, Codex, Cursor veya Antigravity sohbetinizle çalışın.",
                    )
                },
                tr(
                    "Adds a skill and a local connection. No account needed, you approve every change.",
                    "Bir beceri ve yerel bağlantı ekler. Hesap gerekmez, her değişikliği siz onaylarsınız.",
                ),
                programs.clone(),
                if programs.is_some() {
                    tr("Manage AI programs", "YZ programlarını yönet")
                } else {
                    tr("Connect skill", "Skill bağla")
                },
                Icon::Plug,
            ),
            (
                "Meshy 3D",
                if guide {
                    tr(
                        "Generate 3D models. May use credits.",
                        "3B model üretin. Kredi kullanabilir.",
                    )
                } else {
                    tr(
                        "Describe a 3D object or character to generate it. Generation may use credits.",
                        "Bir nesneyi veya karakteri tarif edin, Meshy 3B modelini oluştursun. Üretim kredi kullanabilir.",
                    )
                },
                tr(
                    "Authorize on Meshy’s website. No API key required.",
                    "Meshy sitesinde izin verin. API anahtarı gerekmez.",
                ),
                if v.meshy.is_some() {
                    Some(tr("Connected", "Bağlı").to_owned())
                } else if !v.settings.user.meshy {
                    Some(tr("Disabled in settings", "Ayarlarda kapalı").to_owned())
                } else {
                    None
                },
                if v.meshy.is_some() {
                    tr("Manage Meshy", "Meshy’yi yönet")
                } else {
                    tr("Connect Meshy", "Meshy’yi bağla")
                },
                Icon::Primitive(rengine_core::Shape::Cube),
            ),
        ];
        for (i, (title, what, how, state, action, symbol)) in cards.into_iter().enumerate() {
            let frame = if guide { Frame::NONE } else { card() };
            let color = if i == 0 { CYAN } else { VIOLET };
            // Another program needs no free worker of the chat.
            let button = |ui: &mut Ui| {
                let text = RichText::new(action).size(14.).color(color);
                ui.add_enabled(ready || i == 1, Button::new(text).min_size(vec2(0., 30.)))
                    .on_hover_text(how)
                    .clicked()
            };
            let mut clicked = false;
            frame.show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().interact_size.y = 30.;
                let beside = ui.available_width() > 250.;
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(20., 22.), Sense::hover());
                    icon(ui.painter(), r.center(), 18., symbol, color);
                    ui.label(RichText::new(title).heading().size(17.).color(theme().text));
                    let rest = |ui: &mut Ui| {
                        if !guide {
                            let status = state
                                .as_deref()
                                .unwrap_or_else(|| tr("Not connected", "Bağlı değil"));
                            let status = RichText::new(status).size(13.).color(theme().mid);
                            ui.add(Label::new(status).truncate());
                        }
                    };
                    if beside {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            clicked = button(ui);
                            ui.with_layout(Layout::left_to_right(Align::Center), rest);
                        });
                    } else {
                        rest(ui);
                    }
                });
                // The guide has one line for each choice.
                let line = state.as_deref().filter(|_| guide).unwrap_or(what);
                let line = Label::new(RichText::new(line).color(theme().mid));
                ui.add(if guide { line.truncate() } else { line.wrap() });
                if !guide {
                    ui.weak(how);
                }
                if !beside {
                    clicked = button(ui);
                }
            });
            if clicked && i == 1 {
                self.open_connect();
            } else if clicked {
                if i == 0 {
                    self.ai.usage_tab(ui.ctx())
                } else {
                    self.ai.skill_tab(ui.ctx())
                }
                self.dialog = Some(Dialog::Account);
            }
            if guide && i < 2 {
                ui.separator();
            }
        }
        let first_run = model.home.screen == Screen::Welcome;
        if first_run || !guide && untouched {
            let skip = Button::new(tr("Skip for now", "Şimdilik geç")).min_size(vec2(0., 30.));
            if ui.add_enabled(ready || !first_run, skip).clicked() {
                if first_run {
                    self.skip_connections();
                } else {
                    ui.close();
                }
            }
        }
        if v.account_feedback && v.error {
            ui.colored_label(RED, crate::locale::feedback(&v.message));
            if ui
                .add_enabled(ready, Button::new(tr("Retry…", "Yeniden dene…")))
                .clicked()
            {
                self.ai.clear_key(ui.ctx());
                self.dialog = Some(Dialog::Account);
            }
        }
    }

    pub(crate) fn home_screen(
        &mut self,
        ctx: &egui::Context,
        model: &PanelModel<'_>,
    ) -> PanelOutput {
        let home = model.home;
        if home.screen != Screen::Confirm {
            return self.project_center(ctx, model);
        }
        let viewport = egui::CentralPanel::default()
            .frame(Frame::NONE.fill(theme().inset))
            .show(ctx, |ui| {
                typography(ui);
                let rect = ui.max_rect();
                let width = (rect.width() - 48.).clamp(240., 520.);
                let bounds =
                    egui::Rect::from_center_size(rect.center(), vec2(width, rect.height()));
                let mut prompt = ui.new_child(egui::UiBuilder::new().max_rect(bounds));
                ScrollArea::vertical().show(&mut prompt, |ui| {
                    ui.add_space((rect.height() * 0.5 - 110.).max(12.));
                    card().show(ui, |ui| {
                        ui.set_width(width - 34.);
                        ui.spacing_mut().item_spacing.y = 12.;
                        let guests = home.room.guests();
                        let unsaved = home.dirty || guests == 0;
                        let title = if unsaved {
                            tr("Save your changes?", "Değişiklikleri kaydedelim mi?")
                        } else {
                            tr("Close the room?", "Oda kapatılsın mı?")
                        };
                        ui.label(RichText::new(title).heading().size(23.));
                        if unsaved {
                            ui.label(
                                tr(
                                    "{} has unsaved changes.",
                                    "{} projesinde kaydedilmemiş değişiklikler var.",
                                )
                                .replacen("{}", home.name(), 1),
                            );
                            ui.weak(tr(
                                "If you leave without saving, you lose every edit since the last save.",
                                "Kaydetmeden çıkarsanız son kayıttan sonraki düzenlemeleri kaybedersiniz.",
                            ));
                        }
                        if guests > 0 {
                            let mut text = crate::room::closing(guests);
                            if unsaved {
                                let first = tr("The room closes too.", "Oda da kapanır.");
                                text = format!("{first} {text}");
                            }
                            ui.label(text);
                        }
                        if let Some(msg) = &home.notice {
                            ui.colored_label(RED, crate::locale::feedback(msg));
                        }
                        ui.horizontal_wrapped(|ui| {
                            if !unsaved {
                                let close = tr("Close the room", "Odayı kapat");
                                if crate::assistant::primary(ui, close, true) {
                                    self.file_request = Some(Command::Leave(false));
                                }
                            } else if crate::assistant::primary(ui, tr("Save", "Kaydet"), true) {
                                self.file_request = Some(Command::Leave(true));
                            }
                            if unsaved
                                && ui
                                    .button(tr("Leave without saving", "Kaydetmeden çık"))
                                    .clicked()
                            {
                                self.file_request = Some(Command::Leave(false));
                            }
                            if ui.button(tr("Cancel", "İptal")).clicked() {
                                self.file_request = Some(Command::Cancel);
                            }
                        });
                    });
                });
                ui.response()
            })
            .inner;
        // The room waits for this answer. Its dialog comes back afterwards.
        if let Some(dialog) = self.dialog.filter(|d| !matches!(d, Dialog::Room)) {
            self.modal(ctx, dialog, model)
        } else if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            // The key that closes every other dialog also leaves everything as it is here.
            self.file_request = Some(Command::Cancel);
        }
        PanelOutput {
            viewport,
            overlay: None,
            actions: vec![],
        }
    }
}
