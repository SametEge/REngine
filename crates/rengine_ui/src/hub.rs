//! Local project navigation. The runtime owns all scene files and transitions.
mod center;
pub(crate) use center::typography;

use crate::{
    PanelModel, Panels,
    controls::*,
    panels::{Dialog, PanelOutput},
};
use egui::{Button, Color32, Frame, RichText, ScrollArea, Ui, vec2};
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
        let cards = [
            (
                tr("AI chat", "AI sohbeti"),
                tr(
                    "Ask about the scene and review proposed changes.",
                    "Sahnenle ilgili soru sor veya bir değişiklik iste. Öneriyi inceleyip uygula.",
                ),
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
                "Meshy 3D",
                tr(
                    "Describe a 3D object or character to generate it. Generation may use credits.",
                    "Bir nesneyi veya karakteri tarif et, Meshy 3B modelini oluştursun. Üretim kredi kullanabilir.",
                ),
                tr(
                    "Authorize on Meshy’s website. External agent installation is unavailable.",
                    "Meshy sitesinde izin ver. Harici ajan kurulumu henüz sunulmuyor.",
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
            frame.show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(20., 22.), egui::Sense::hover());
                    icon(
                        ui.painter(),
                        r.center(),
                        18.,
                        symbol,
                        if i == 0 { CYAN } else { VIOLET },
                    );
                    ui.label(RichText::new(title).heading().size(17.).color(theme().text));
                    if !guide || state.is_some() {
                        let status = state
                            .as_deref()
                            .unwrap_or_else(|| tr("Not connected", "Bağlı değil"));
                        ui.label(RichText::new(status).size(13.).color(theme().mid));
                    }
                });
                ui.label(RichText::new(what).color(theme().mid));
                if !guide {
                    ui.weak(how);
                }
                let action_color = if i == 0 { CYAN } else { VIOLET };
                if ui
                    .add_enabled(
                        ready,
                        Button::new(RichText::new(action).size(14.).color(action_color))
                            .min_size(vec2(0., 30.)),
                    )
                    .on_hover_text(how)
                    .clicked()
                {
                    if i == 0 {
                        self.ai.usage_tab(ui.ctx())
                    } else {
                        self.ai.skill_tab(ui.ctx())
                    }
                    self.dialog = Some(Dialog::Account);
                }
            });
            if guide && i == 0 {
                ui.separator();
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
                        ui.label(
                            RichText::new(tr(
                                "Save your changes?",
                                "Değişiklikleri kaydedelim mi?",
                            ))
                            .heading()
                            .size(23.),
                        );
                        ui.label(
                            tr(
                                "{} has unsaved changes.",
                                "{} projesinde kaydedilmemiş değişiklikler var.",
                            )
                            .replacen("{}", home.name(), 1),
                        );
                        ui.weak(tr(
                            "If you leave without saving, you lose every edit since the last save.",
                            "Kaydetmeden çıkarsan son kayıttan sonraki düzenlemeleri kaybedersin.",
                        ));
                        if let Some(msg) = &home.notice {
                            ui.colored_label(RED, crate::locale::feedback(msg));
                        }
                        ui.horizontal_wrapped(|ui| {
                            if crate::assistant::primary(ui, tr("Save", "Kaydet"), true) {
                                self.file_request = Some(Command::Leave(true));
                            }
                            if ui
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
        if let Some(dialog) = self.dialog {
            self.modal(ctx, dialog, model)
        }
        PanelOutput {
            viewport,
            overlay: None,
            actions: vec![],
        }
    }
}
