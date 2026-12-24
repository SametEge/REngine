//! Account metadata shown in the editor. No keys, tokens or endpoint strings.
use crate::{
    AssistantView, Attachments, Request,
    assistant::{Assistant, heading},
    controls::*,
};
use egui::{Button, RichText, Ui, vec2};
use rengine_ai::provider::profiles::{Profile, local, now};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

mod report;

/// Commands that never carry credentials.
pub enum Command {
    /// Start an interactive browser session only after a user click.
    Login(rengine_ai::provider::Provider, String),
    /// Refresh this profile's read-only catalog.
    Models(Uuid),
    /// Verify the selected model on this exact profile before switching.
    ChooseModel(Uuid, String),
    /// Test and select a profile.
    Select(Uuid),
    /// Stop using the verified profile without deleting its credentials.
    Disconnect,
    /// Refresh without selecting.
    Refresh(Uuid),
    /// Change local display name.
    Rename(Uuid, String),
    /// Move by one position.
    Move(Uuid, bool),
    /// Select a backup candidate.
    Backup(Uuid, bool),
    /// Opt in to cross-provider fallback.
    Automatic(bool),
    /// Delete a stored profile and its credential.
    Remove(Uuid),
    /// Explicit approval for one rechecked request after reset.
    Arm(bool),
    /// Check and review the held message on the selected account.
    Resume,
    /// Release the held request without sending.
    Dismiss,
}
/// A single rejected chat turn. No remote tool command can enter this queue.
#[derive(Clone, Serialize, Deserialize)]
pub struct Hold {
    /// Durable claim identity.
    pub id: Uuid,
    /// Original profile.
    pub source: Uuid,
    /// Original model.
    pub model: String,
    /// Thread index of the rejected user message.
    pub index: usize,
    /// Project and thread fingerprint.
    pub checkpoint: Vec<u8>,
    /// Explicit metadata selection for this request.
    pub attachments: Attachments,
    /// Official UTC eligibility time.
    pub reset: Option<i64>,
    /// One-time approval, scoped to this request.
    pub armed: bool,
    /// The scheduled read-only reset check was already attempted.
    #[serde(default)]
    pub checked: bool,
    /// Rate limit rather than billing.
    pub throttle: bool,
}
/// A read-only model list isolated to one credential. Never serialized with the project.
#[derive(Default)]
pub struct Catalog {
    /// Provider-issued identifiers.
    pub ids: Vec<String>,
    /// Last success, UTC.
    pub updated: i64,
    /// A list request is running.
    pub loading: bool,
    /// Last refresh failed. A previous snapshot may still be usable.
    pub failed: bool,
}
/// Local editor data. Connection and consent are never inferred from a saved row.
#[derive(Default)]
pub struct Accounts {
    /// Per-profile model lists, indexed by credential slot.
    pub catalogs: std::collections::BTreeMap<Uuid, Catalog>,
    /// Unsaved API form's read-only preview, bound to an edit nonce.
    pub preview: Option<(Uuid, Vec<String>)>,
    /// Profiles in user order.
    pub rows: Vec<Profile>,
    /// Selected credential.
    pub active: Option<Uuid>,
    /// Opt in to backup checks.
    pub automatic: bool,
    /// Turn blocked by a confirmed rejection.
    pub hold: Option<Hold>,
}
impl Accounts {
    /// Match the same credential that the chat worker would use. Do not combine accounts.
    pub fn source(&self, provider: rengine_ai::provider::Provider) -> Option<&Profile> {
        if let Some(row) = self.selected().filter(|p| p.provider == provider) {
            return Some(row);
        }
        let mut matches = self.rows.iter().filter(|p| p.provider == provider);
        let first = matches.next()?;
        matches.next().is_none().then_some(first)
    }
    /// Current profile metadata, if any.
    pub fn selected(&self) -> Option<&Profile> {
        self.rows.iter().find(|p| Some(p.id) == self.active)
    }
}
/// Keep labels short and reject common credential and URL formats.
pub fn valid_name(name: &str) -> bool {
    (1..=40).contains(&name.chars().count())
        && name == name.trim()
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || " ._-·".contains(c))
        && !["sk-", "aiza", "msy_", "hf_", "bearer ", "eyj"]
            .iter()
            .any(|s| name.to_lowercase().contains(s))
}

fn profile_header(ui: &mut Ui, row: &Profile, active: bool) {
    let state = match row.state.as_str() {
        "Verified" => tr("Verified", "Doğrulandı"),
        "Quota" => tr("Quota reached", "Kota dolu"),
        "Rate limit" => tr("Rate limit", "Hız sınırı"),
        "Access denied" => tr("Access denied", "Erişim reddedildi"),
        "Context full" => tr("Context full", "Bağlam dolu"),
        "Billing" => tr("Billing", "Ödeme sorunu"),
        _ => tr("Check required", "Kontrol gerekli"),
    };
    let tone = match row.state.as_str() {
        "Verified" => CYAN,
        "Quota" | "Access denied" | "Billing" => RED,
        "Rate limit" | "Context full" => VIOLET,
        _ => theme().mid,
    };
    ui.horizontal_wrapped(|ui| {
        ui.add(egui::Label::new(heading(ui, &row.name, 19.)).truncate())
            .on_hover_text(&row.name);
        if active {
            ui.colored_label(CYAN, tr("Active", "Etkin"));
        }
        egui::Frame::new()
            .inner_margin(egui::Margin::symmetric(9, 4))
            .corner_radius(6)
            .fill(tone.gamma_multiply(0.13))
            .show(ui, |ui| {
                ui.add(egui::Label::new(RichText::new(state).color(tone).size(14.)).extend());
            });
    });
    let detail = format!("{}   /   {}", row.provider.label(), row.model);
    let updated = row.report.updated;
    let model = |ui: &mut Ui| {
        ui.add(egui::Label::new(RichText::new(&detail).color(theme().mid)).truncate())
            .on_hover_text(&detail);
    };
    let time = |ui: &mut Ui| {
        let text = format!(
            "{}  {}",
            tr("Last update", "Son güncelleme"),
            report::stamp(updated)
        );
        ui.label(RichText::new(text).color(theme().mid).size(14.))
            .on_hover_text(local(updated));
    };
    if updated > 0 && ui.available_width() > 540. {
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                time(ui);
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), model);
            });
        });
    } else {
        model(ui);
        if updated > 0 {
            time(ui);
        }
    }
}

fn waiting_message(ui: &mut Ui, v: &AssistantView, h: &Hold) -> Option<Command> {
    let a = &v.accounts;
    let mut cmd = None;
    ui.label(heading(ui, tr("Pending message", "Bekleyen mesaj"), 17.).color(VIOLET));
    if let Some(profile) = a.rows.iter().find(|row| row.id == h.source) {
        ui.label(format!(
            "{}   /   {}   /   {}",
            profile.provider.label(),
            profile.name,
            h.model
        ));
    } else {
        ui.label(&h.model);
    }
    if let Some(prompt) = v.chat.get(h.index) {
        ui.add(egui::Label::new(&prompt.text).truncate())
            .on_hover_text(&prompt.text);
    }
    if let Some(t) = h.reset {
        report::reset(ui, tr("Reset", "Yenilenme"), t);
        let mut armed = h.armed;
        let consent = tr(
            "After reset, verify and send this message once on the original profile. Charges may apply.",
            "Kota yenilenince ilk profili doğrula ve mesajı bir kez gönder. Ücret oluşabilir.",
        );
        if crate::controls::tick(ui, &mut armed, consent).changed() {
            cmd = Some(Command::Arm(armed));
        }
    } else {
        ui.weak(tr(
            "Reset unknown. Manual review only.",
            "Yenilenme zamanı bilinmiyor. Yalnızca elle devam edilebilir.",
        ));
    }
    ui.horizontal_wrapped(|ui| {
        if ui
            .add_enabled(
                a.active.is_some(),
                Button::new(tr("Review & resume", "İncele ve sürdür")),
            )
            .clicked()
        {
            cmd = Some(Command::Resume);
        }
        if ui
            .button(tr("Dismiss wait", "Beklemeyi iptal et"))
            .clicked()
        {
            cmd = Some(Command::Dismiss);
        }
    });
    cmd
}

impl Assistant {
    pub(super) fn usage(&mut self, ui: &mut Ui, v: &AssistantView) {
        let a = &v.accounts;
        let mut cmd = None;
        if let Some(h) = &a.hold {
            egui::Frame::new()
                .fill(theme().header)
                .stroke((1., VIOLET))
                .corner_radius(10)
                .inner_margin(14)
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    cmd = waiting_message(ui, v, h);
                });
        }

        if a.rows.is_empty() {
            ui.label(heading(
                ui,
                tr("Connect your first account", "İlk hesabınızı bağlayın"),
                20.,
            ));
            ui.add_space(4.);
            self.sign_in_buttons(ui, v);
            ui.add_space(6.);
            ui.separator();
            ui.label(heading(
                ui,
                tr("API key or local server", "API anahtarı veya yerel sunucu"),
                18.,
            ));
            ui.weak(tr(
                "Connect Claude, OpenAI, Gemini or a local model.",
                "Claude, OpenAI, Gemini veya yerel bir model bağlayın.",
            ));
            ui.horizontal_wrapped(|ui| {
                if ui
                    .button(tr("Claude · API key", "Claude · API anahtarı"))
                    .clicked()
                {
                    self.prepare_account(
                        ui.ctx(),
                        crate::ChatChoice {
                            provider: rengine_ai::provider::Provider::Anthropic,
                            model: String::new(),
                            effort: Default::default(),
                        },
                    );
                }

                if ui
                    .button(tr("More providers", "Diğer sağlayıcılar"))
                    .clicked()
                {
                    self.prepare_account(ui.ctx(), v.desired());
                }
            });
        }
        for (i, row) in a.rows.iter().enumerate() {
            let active = a.active == Some(row.id);
            ui.push_id(row.id, |ui| {
                egui::Frame::new()
                    .fill(theme().inset)
                    .corner_radius(10)
                    .inner_margin(egui::Margin::symmetric(
                        if ui.available_width() < 440. { 12 } else { 18 },
                        14,
                    ))
                    .stroke((1., if active { CYAN } else { theme().border }))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.spacing_mut().item_spacing.y = 5.;
                        if ui.available_width() < 440. {
                            ui.spacing_mut().button_padding.x = 7.;
                            ui.spacing_mut().item_spacing.x = 6.;
                        }
                        profile_header(ui, row, active);
                        ui.separator();
                        report::show(ui, &row.report);
                        ui.add_space(7.);
                        self.profile_actions(ui, v, i, &mut cmd);
                    });
            });
        }
        if v.active.is_some()
            && a.selected().is_none()
            && ui
                .button(tr("Disconnect AI account", "AI bağlantısını kes"))
                .clicked()
        {
            cmd = Some(Command::Disconnect);
        }
        if !a.rows.is_empty() || a.automatic {
            ui.add_space(3.);
            let mut auto = a.automatic;
            ui.horizontal_wrapped(|ui| {
                if crate::controls::tick(
                    ui,
                    &mut auto,
                    tr(
                        "Check approved backups when quota runs out",
                        "Kota bittiğinde seçtiğim yedekleri kontrol et",
                    ),
                )
                .changed()
                {
                    cmd = Some(Command::Automatic(auto));
                }
                ui.label(
                    RichText::new(tr(
                        "Different providers only. Sending requires approval.",
                        "Yalnızca farklı sağlayıcılar. Gönderim onay gerektirir.",
                    ))
                    .size(14.)
                    .color(theme().mid),
                );
            });
        }
        if let Some(balance) = &v.meshy {
            ui.label(crate::locale::meshy_balance(balance));
        }
        if let Some(action) = cmd {
            self.rename = None;
            self.request = Some(Request::Profiles(action));
        }
    }

    fn profile_actions(
        &mut self,
        ui: &mut Ui,
        v: &AssistantView,
        i: usize,
        cmd: &mut Option<Command>,
    ) {
        let a = &v.accounts;
        let row = &a.rows[i];
        let id = row.id;
        let active = a.active == Some(id);
        let compact = ui.available_width() < 440.;
        let editing = self.rename.as_ref().is_some_and(|(slot, _)| *slot == id);
        ui.horizontal_wrapped(|ui| {
            if !active
                && ui
                    .add(
                        Button::new(RichText::new(tr("Select", "Seç")).color(CYAN))
                            .fill(ACTIVE)
                            .min_size(vec2(if compact { 48. } else { 75. }, 32.)),
                    )
                    .clicked()
            {
                *cmd = Some(Command::Select(id));
            }
            if ui
                .button(tr("Test & refresh", "Test et ve yenile"))
                .clicked()
            {
                *cmd = Some(Command::Refresh(id));
            }
            let opened = self
                .profile_models
                .as_ref()
                .is_some_and(|(slot, _, _)| *slot == id);
            if ui
                .add(Button::new(tr("Models", "Modeller")).selected(opened))
                .clicked()
            {
                self.profile_models = if opened {
                    None
                } else {
                    if a.catalogs.get(&id).is_none_or(|c| {
                        !c.loading && (c.failed || now().saturating_sub(c.updated) >= 1800)
                    }) {
                        *cmd = Some(Command::Models(id));
                    }
                    Some((id, row.model.clone(), String::new()))
                };
            }

            let mut backup = row.backup;
            let allowed = matches!(
                row.provider,
                rengine_ai::provider::Provider::OpenAi
                    | rengine_ai::provider::Provider::Anthropic
                    | rengine_ai::provider::Provider::Gemini
            );
            if allowed && crate::controls::tick(ui, &mut backup, tr("Backup", "Yedek")).changed() {
                *cmd = Some(Command::Backup(id, backup));
            }

            if ui
                .add(Button::new(tr("Edit", "Düzenle")).selected(editing))
                .clicked()
            {
                self.rename = (!editing).then(|| (id, row.name.clone()));
            }
            if active
                && v.active.is_some()
                && ui
                    .button(tr("Disconnect AI account", "AI bağlantısını kes"))
                    .clicked()
            {
                *cmd = Some(Command::Disconnect);
            }
        });
        if let Some((slot, model, query)) = &mut self.profile_models
            && *slot == id
        {
            ui.separator();
            if let Some(cache) = a.catalogs.get(&id) {
                if cache.loading {
                    ui.spinner();
                } else if cache.failed {
                    ui.weak(tr("Could not refresh models.", "Modeller yenilenemedi."));
                }
                if !cache.ids.is_empty() {
                    crate::preferences::model_list(ui, &cache.ids, model, query, true);
                }
            }
            ui.add(
                egui::TextEdit::singleline(model)
                    .char_limit(160)
                    .desired_width(f32::INFINITY),
            );
            if crate::assistant::primary(
                ui,
                tr("Verify & use", "Doğrula ve kullan"),
                crate::safe_model_id(model),
            ) {
                *cmd = Some(Command::ChooseModel(id, model.clone()));
                self.profile_models = None;
            }
        }

        if let Some((editing, text)) = &mut self.rename
            && *editing == id
        {
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(i > 0, Button::new(tr("Move up", "Yukarı taşı")))
                    .clicked()
                {
                    *cmd = Some(Command::Move(id, true));
                }
                if ui
                    .add_enabled(
                        i + 1 < a.rows.len(),
                        Button::new(tr("Move down", "Aşağı taşı")),
                    )
                    .clicked()
                {
                    *cmd = Some(Command::Move(id, false));
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.add(
                    egui::TextEdit::singleline(text)
                        .margin(egui::Margin::symmetric(8, 6))
                        .desired_width(175.)
                        .char_limit(40),
                );
                if ui
                    .add_enabled(valid_name(text), Button::new(tr("Rename", "Adlandır")))
                    .clicked()
                {
                    *cmd = Some(Command::Rename(id, text.clone()));
                }
                if ui
                    .button(
                        RichText::new(if row.provider == rengine_ai::provider::Provider::Codex {
                            tr(
                                "Sign out and remove profile",
                                "Oturumu kapat ve profili sil",
                            )
                        } else {
                            tr(
                                "Delete saved profile and key",
                                "Kayıtlı profili ve anahtarı sil",
                            )
                        })
                        .color(RED),
                    )
                    .clicked()
                {
                    *cmd = Some(Command::Remove(id));
                }
            });
        }
    }
}
