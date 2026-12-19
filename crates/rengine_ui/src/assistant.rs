//! Local account forms, asset tools and a review bar. No credentials in panel snapshots.
use egui::{Button, ComboBox, RichText, ScrollArea, TextEdit, Ui, vec2};
use rengine_ai::provider::{self, Account, Provider};
use rengine_assets::blender;
use zeroize::Zeroize;

use crate::{PanelModel, Panels, controls::*, panels::Dialog};

/// One user gesture. Intentionally neither printable nor serializable.
pub enum Request {
    /// Test and persist a provider account.
    Connect(Account),
    /// Verify a stored account and make it active for this window.
    Check(Provider),
    /// Remove one provider from the credential store.
    Forget(Provider),
    /// Request a scene proposal with the active provider.
    Ask(String),
    /// Start browser authorization.
    MeshyConnect,
    /// Check credit balance using stored authorization.
    MeshyCheck,
    /// Remove Meshy credentials.
    MeshyForget,
    /// Refresh the personal model list.
    Library,
    /// Review importing a previously generated library item.
    Import(usize),
    /// Review the exact Meshy prompt before spending credits.
    Generate(String),
    /// Review refining the latest generated mesh with textures.
    Refine,
    /// Review the download quota before importing the current result.
    Download,
    /// Check a pending task again.
    Track,
    /// Resume an ambiguous generation using its original request ID.
    Retry,
    /// Probe local Blender.
    CheckBlender,
    /// Start an explicit local modeling job.
    Blender(String, f32, f32),
    /// Approve the current review only.
    Accept,
    /// Drop the pending proposal or cancel local work.
    Cancel,
}

/// Information shown before performing a sensitive action or committing edits.
pub struct Review {
    /// Compact description for the review bar.
    pub title: String,
    /// Full provider input, affected objects or proposed operation.
    pub detail: String,
    /// Explicit action label.
    pub confirm: &'static str,
    /// True while a staged scene is presented instead of the committed project.
    pub preview: bool,
}

/// Sanitized local account and workflow state, excluded from project data.
#[derive(Default)]
pub struct AssistantView {
    /// Verified provider and model.
    pub active: Option<(Provider, String)>,
    /// Last verified credit summary.
    pub meshy: Option<String>,
    /// Version verified by the local probe.
    pub blender: Option<String>,
    /// Display labels for available personal models.
    pub library: Vec<String>,
    /// A background worker is active.
    pub busy: bool,
    /// A stopped remote task can still spend credits.
    pub tracking: bool,
    /// The current feedback belongs to the accounts dialog.
    pub account_feedback: bool,
    /// A completed mesh is ready to download.
    pub ready: bool,
    /// The latest successful preview can be refined.
    pub can_refine: bool,
    /// A task can be polled again.
    pub resumable: bool,
    /// Retain the original Meshy request ID for a safe retry.
    pub retry: bool,
    /// A decision is required.
    pub review: Option<Review>,
    /// Single-line worker feedback.
    pub message: String,
    /// Last operation failed.
    pub error: bool,
}

#[derive(Clone, Copy, PartialEq, Default)]
enum Tool {
    #[default]
    Scene,
    Meshy,
    Blender,
}

pub(crate) struct Assistant {
    provider: Provider,
    model: String,
    endpoint: String,
    key: String,
    tab: Tool,
    tool: Tool,
    pub(super) request: Option<Request>,
    shape: &'static str,
    height: f32,
    ratio: f32,
}

impl Default for Assistant {
    fn default() -> Self {
        let provider = Provider::OpenAi;
        Self {
            provider,
            model: provider.default_model().into(),
            endpoint: provider.default_endpoint().into(),
            key: String::new(),
            tab: Tool::Scene,
            tool: Tool::Scene,
            request: None,
            shape: "barrel",
            height: 1.2,
            ratio: 1.,
        }
    }
}

impl Drop for Assistant {
    fn drop(&mut self) {
        self.key.zeroize();
    }
}

pub(super) fn primary(ui: &mut Ui, text: &str, enabled: bool) -> bool {
    ui.add_enabled(
        enabled,
        Button::new(RichText::new(text).color(MINT).strong())
            .fill(ACTIVE)
            .min_size(vec2(70., 28.)),
    )
    .clicked()
}

fn tabs(ui: &mut Ui, current: &mut Tool, account: bool) {
    for (id, title) in [
        (Tool::Scene, if account { "AI provider" } else { "Scene" }),
        (Tool::Meshy, "Meshy"),
        (Tool::Blender, "Blender"),
    ] {
        ui.selectable_value(current, id, title);
    }
}

fn feedback(ui: &mut Ui, view: &AssistantView) {
    if !view.message.is_empty() {
        ui.add(
            egui::Label::new(RichText::new(&view.message).size(12.).color(if view.error {
                RED
            } else {
                MID
            }))
            .truncate(),
        )
        .on_hover_text(&view.message);
    }
}

impl Panels {
    /// Take the pending intent once even if egui discarded a layout pass.
    pub fn take_request(&mut self) -> Option<Request> {
        self.ai.request.take()
    }

    pub(super) fn assistant(&mut self, ui: &mut Ui, model: &PanelModel<'_>) {
        let v = model.assistant;
        let a = &mut self.ai;
        let area = ui.max_rect().shrink2(vec2(
            14.,
            ((ui.max_rect().height() - 94.) * 0.5).clamp(8., 19.),
        ));
        ui.scope_builder(egui::UiBuilder::new().max_rect(area), |ui| {
            ui.set_width(area.width());
            ui.spacing_mut().item_spacing = vec2(6., 8.);
            if let Some(review) = &v.review {
                if !review.preview {
                    ui.strong(&review.title);
                    ui.weak("Review the request before continuing.");
                    return;
                }
                ui.horizontal(|ui| {
                    ui.colored_label(MINT, "Scene preview");
                    ui.add(egui::Label::new(&review.title).truncate())
                        .on_hover_text(&review.title);
                });
                ui.horizontal(|ui| {
                    if primary(ui, review.confirm, true) {
                        a.request = Some(Request::Accept);
                    }
                    if ui.button("Discard").clicked() {
                        a.request = Some(Request::Cancel);
                    }
                    if ui.button("Details").clicked() {
                        self.dialog = Some(Dialog::Review);
                    }
                });
                ui.add(
                    egui::Label::new(RichText::new(&review.detail).size(12.).color(MID)).truncate(),
                )
                .on_hover_text(&review.detail);
                return;
            }
            if v.busy {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.strong("Working");
                    if ui
                        .button(if v.tracking {
                            "Stop tracking"
                        } else {
                            "Cancel"
                        })
                        .clicked()
                    {
                        a.request = Some(Request::Cancel);
                    }
                });
                feedback(ui, v);
                if v.tracking {
                    ui.colored_label(
                        MID,
                        "Stopping locally cannot undo remote work, charges or quota use.",
                    );
                }
                return;
            }
            ui.horizontal(|ui| {
                if area.width() > 510. {
                    ui.colored_label(MINT, RichText::new("AI Assistant").strong());
                    ui.separator();
                }
                tabs(ui, &mut a.tool, false);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .button(format!("Drafts ({})", self.drafts.len()))
                        .clicked()
                    {
                        self.dialog = Some(Dialog::Drafts);
                    }
                    if a.tool != Tool::Scene && ui.button("Setup").clicked() {
                        a.tab = a.tool;
                        self.dialog = Some(Dialog::Account);
                    }
                });
            });
            if model.playing {
                ui.label("Stop the playtest to edit the scene.");
                return;
            }
            match a.tool {
                Tool::Blender => {
                    ui.horizontal(|ui| {
                        ComboBox::from_id_salt("model_shape")
                            .width(88.)
                            .selected_text(a.shape)
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut a.shape, "selected", "selected");
                                for &shape in blender::SHAPES {
                                    ui.selectable_value(&mut a.shape, shape, shape);
                                }
                            });
                        ui.add(
                            egui::DragValue::new(&mut a.height)
                                .range(0.01..=1000.)
                                .speed(0.02)
                                .suffix(" m"),
                        )
                        .on_hover_text("Target height");
                        ui.add(
                            egui::DragValue::new(&mut a.ratio)
                                .range(0.01..=1.)
                                .speed(0.01)
                                .prefix("Keep "),
                        )
                        .on_hover_text("Fraction of triangles to retain");
                        if primary(ui, "Preview", true) {
                            a.request = Some(Request::Blender(a.shape.into(), a.height, a.ratio));
                        }
                    });
                }
                Tool::Scene | Tool::Meshy => {
                    let meshy = a.tool == Tool::Meshy;
                    let connected = if meshy {
                        v.meshy.is_some()
                    } else {
                        v.active.is_some()
                    };
                    ui.horizontal(|ui| {
                        let width = (ui.available_width() - 136.).max(60.);
                        let response = ui.add_sized(
                            [width, 30.],
                            TextEdit::singleline(&mut self.draft)
                                .char_limit(4096)
                                .hint_text(if meshy {
                                    "Describe a 3D model…"
                                } else {
                                    "Describe a scene change…"
                                }),
                        );
                        let enter =
                            response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                        let full = !self.draft.trim().is_empty();
                        if ui
                            .add_enabled(full, Button::new("Draft"))
                            .on_hover_text("Save privately in this window")
                            .clicked()
                        {
                            self.drafts.push(std::mem::take(&mut self.draft));
                        } else if primary(
                            ui,
                            if !connected {
                                "Connect"
                            } else if meshy {
                                "Review"
                            } else {
                                "Send"
                            },
                            !connected || full,
                        ) || (enter && full)
                        {
                            if !connected {
                                a.tab = a.tool;
                                self.dialog = Some(Dialog::Account);
                            } else if meshy {
                                a.request = Some(Request::Generate(self.draft.trim().into()));
                            } else {
                                a.request = Some(Request::Ask(self.draft.trim().into()));
                            }
                        }
                    });
                }
            }
            if !v.message.is_empty() {
                feedback(ui, v);
            } else {
                let hint = match a.tool {
                    Tool::Scene => v.active.as_ref().map_or(
                        "Send shares your prompt and scene context with the selected provider."
                            .into(),
                        |(p, m)| {
                            format!(
                                "{}  /  {m}    ·    Review changes before applying",
                                p.label()
                            )
                        },
                    ),
                    Tool::Meshy => {
                        "Generation uses Meshy credits. Open Setup for your models.".into()
                    }
                    Tool::Blender => {
                        "Local workspace    ·    Choose a shape, height and mesh reduction.".into()
                    }
                };
                ui.add(egui::Label::new(RichText::new(hint).size(12.).color(MID)).truncate());
            }
        });
    }
}

impl Assistant {
    pub(super) fn clear_key(&mut self, ctx: &egui::Context) {
        self.key.zeroize();
        ctx.data_mut(|data| {
            data.remove::<egui::text_edit::TextEditState>(egui::Id::new("provider_secret"))
        });
    }

    pub(super) fn accounts(&mut self, ui: &mut Ui, model: &PanelModel<'_>) {
        let view = model.assistant;
        let old = self.tab;
        ui.horizontal(|ui| tabs(ui, &mut self.tab, true));
        if old != self.tab {
            self.clear_key(ui.ctx());
        }
        ui.separator();
        ui.add_space(4.);
        let height = (ui.ctx().content_rect().height() - 205.).max(140.);
        let editable = !model.playing && !view.busy && view.review.is_none();
        ScrollArea::vertical().max_height(height).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.add_enabled_ui(editable, |ui| match self.tab {
                Tool::Scene => self.provider_form(ui, view),
                Tool::Meshy => self.meshy_form(ui, view),
                Tool::Blender => self.blender_form(ui, view),
            });
        });
        ui.add_space(6.);
        ui.separator();
        if model.playing {
            ui.weak("Stop the playtest to manage connections.");
        } else if view.review.is_some() {
            ui.weak("Finish or discard the current review first.");
        } else {
            if view.busy
                && ui
                    .button(if view.tracking {
                        "Stop tracking"
                    } else {
                        "Cancel"
                    })
                    .clicked()
            {
                self.request = Some(Request::Cancel);
            }
            if (view.account_feedback || view.busy) && !view.message.is_empty() {
                ui.colored_label(if view.error { RED } else { MID }, &view.message);
            } else {
                ui.weak("Accounts stay on this device. Never paste credentials into chat.");
            }
        }
    }

    fn blender_form(&mut self, ui: &mut Ui, view: &AssistantView) {
        ui.strong("Local Blender workspace");
        ui.label("Create a mesh or optimize a copy of the selected object. Your open Blender document stays untouched.");
        if let Some(version) = &view.blender {
            ui.colored_label(MINT, version);
        }
        ui.horizontal(|ui| {
            if ui.button("Check installation").clicked() {
                self.request = Some(Request::CheckBlender);
            }
            if primary(ui, "Open tools", true) {
                self.tool = Tool::Blender;
                ui.close();
            }
        });
    }

    fn provider_form(&mut self, ui: &mut Ui, v: &AssistantView) {
        if let Some((p, m)) = &v.active {
            ui.colored_label(MINT, format!("Active    {}  /  {m}", p.label()));
        }
        let old = self.provider;
        ui.horizontal(|ui| {
            ComboBox::from_id_salt("provider")
                .width(154.)
                .selected_text(self.provider.label())
                .show_ui(ui, |ui| {
                    for p in provider::ALL {
                        ui.selectable_value(&mut self.provider, p, p.label());
                    }
                });
            if old != self.provider {
                self.model = self.provider.default_model().into();
                self.endpoint = self.provider.default_endpoint().into();
                self.clear_key(ui.ctx());
            }
            ui.add(
                TextEdit::singleline(&mut self.model)
                    .hint_text("Model ID")
                    .char_limit(192)
                    .desired_width(f32::INFINITY),
            );
        });
        if matches!(self.provider, Provider::Compatible | Provider::Ollama) {
            ui.label("API base URL");
            ui.add(
                TextEdit::singleline(&mut self.endpoint)
                    .desired_width(f32::INFINITY)
                    .char_limit(512),
            );
        }
        ui.label("API key");
        ui.add(
            TextEdit::singleline(&mut self.key)
                .id(egui::Id::new("provider_secret"))
                .desired_width(f32::INFINITY)
                .char_limit(2048)
                .password(true)
                .hint_text("Optional for local servers"),
        );
        ui.weak("Test a new account and save it in the OS credential store, or reconnect with a saved account.");
        ui.horizontal(|ui| {
            if primary(ui, "Test & save", !self.model.trim().is_empty()) {
                self.request = Some(Request::Connect(Account {
                    provider: self.provider,
                    model: self.model.trim().into(),
                    endpoint: self.endpoint.trim().into(),
                    key: std::mem::take(&mut self.key),
                }));
                self.clear_key(ui.ctx());
            }
            if ui.button("Use saved").clicked() {
                self.request = Some(Request::Check(self.provider));
                self.clear_key(ui.ctx());
            }
            if ui
                .button("Forget")
                .on_hover_text("Delete the saved credential for this provider")
                .clicked()
            {
                self.request = Some(Request::Forget(self.provider));
                self.clear_key(ui.ctx());
            }
        });
        ui.weak("Send shares your prompt, selection, sun settings and up to 128 objects with the active provider.");
    }

    fn meshy_form(&mut self, ui: &mut Ui, v: &AssistantView) {
        ui.strong("Meshy 3D");
        if let Some(summary) = &v.meshy {
            ui.colored_label(MINT, summary);
        } else {
            ui.label("Sign in on Meshy's website and approve REngine. No API key required.");
        }
        ui.horizontal_wrapped(|ui| {
            if v.meshy.is_none() && primary(ui, "Connect Meshy", true) {
                self.request = Some(Request::MeshyConnect);
            }
            if ui
                .button(if v.meshy.is_some() {
                    "Refresh balance"
                } else {
                    "Use saved"
                })
                .clicked()
            {
                self.request = Some(Request::MeshyCheck);
            }
            if ui.button("Disconnect").clicked() {
                self.request = Some(Request::MeshyForget);
            }
        });
        if v.meshy.is_some() {
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                if primary(ui, "New model", true) {
                    self.tool = Tool::Meshy;
                    ui.close();
                }
                if ui.button("My models").clicked() {
                    self.request = Some(Request::Library);
                }
                if v.ready && ui.button("Download GLB").clicked() {
                    self.request = Some(Request::Download);
                    ui.close();
                }
                if v.can_refine && ui.button("Add textures").clicked() {
                    self.request = Some(Request::Refine);
                    ui.close();
                }
                if v.resumable && ui.button("Resume tracking").clicked() {
                    self.request = Some(Request::Track);
                    ui.close();
                }
                if v.retry && ui.button("Review retry").clicked() {
                    self.request = Some(Request::Retry);
                    ui.close();
                }
            });
            for (i, name) in v.library.iter().enumerate() {
                ui.horizontal(|ui| {
                    if ui.button("Import").clicked() {
                        self.request = Some(Request::Import(i));
                        ui.close();
                    }
                    ui.add(egui::Label::new(name).truncate());
                });
            }
        }
        ui.weak("Checking your balance is free. Generating and texturing spend credits. Downloads can use your plan allowance.");
    }
}
