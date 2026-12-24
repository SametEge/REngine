//! Local account forms, asset tools and a review bar. No credentials in panel snapshots.
use egui::{
    Align2, Button, Color32, ComboBox, FontId, Rect, RichText, ScrollArea, TextEdit, TextStyle, Ui,
    pos2, vec2,
};
use rengine_ai::provider::chat::Entry;
use rengine_ai::provider::{self, Account, Provider};
use rengine_assets::blender;
use rengine_core::EntityUid;

mod chat;
mod context;
pub use context::Meter;
use provider::context::{Preferences, Summary};

/// Context explicitly shared from the editor with the current message.
#[derive(Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Attachments {
    /// Include the bounded project snapshot.
    pub scene: bool,
    /// Include the current selection.
    pub selection: bool,
    /// Pinned scene objects, including imported models.
    pub pins: Vec<EntityUid>,
}
impl Default for Attachments {
    fn default() -> Self {
        Self {
            scene: true,
            selection: true,
            pins: Vec::new(),
        }
    }
}
use zeroize::Zeroize;

use crate::{PanelModel, Panels, controls::*, panels::Dialog};

/// One user gesture. Intentionally neither printable nor serializable.
pub enum Request {
    /// Save local preferences without connecting a service.
    SaveSettings(crate::Settings),
    /// Switch the editor language without touching other preferences.
    Language(bool),
    /// Override effort for the next messages in this conversation.
    Effort(provider::reasoning::Effort),
    /// Drop the local conversation override.
    FollowProject,
    /// Revoke a previously approved destination for project data.
    RevokeShare(Provider),
    /// Test and persist a provider account.
    Connect(String, Account),
    /// Discover a model before storing a new credential.
    Discover(uuid::Uuid, Account),
    /// Manage a named local profile or a held chat request.
    Profiles(crate::accounts::Command),
    /// Verify a stored account and make it active for this window.
    Check(Provider),
    /// Verify a chosen model using an existing local credential.
    UseSaved(Provider, String),
    /// Remove one provider from the credential store.
    Forget(Provider),
    /// Submit a message using the active connection.
    Ask(String, Attachments),
    /// Change the local context policy for the displayed model.
    ContextPolicy(bool, u8, Option<usize>),
    /// Fold older entries locally without contacting any service.
    Compact(String, Attachments),
    /// Use another verified model for the saved profile in this window.
    SelectModel(Provider, String),
    /// Start a new chat or reopen a project conversation.
    Conversation(Option<usize>),
    /// Start browser authorization.
    MeshyConnect,
    /// Check credit balance using stored authorization.
    MeshyCheck,
    /// Remove Meshy credentials.
    MeshyForget,
    /// Refresh the personal model list.
    Library,
    /// Resume a persisted player job, optionally using the local biped rig.
    Character(usize, bool),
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
    /// Account metadata and pending request status.
    pub accounts: crate::accounts::Accounts,
    /// Persisted user preferences and defaults for this project.
    pub settings: crate::Settings,
    /// Sanitized storage failure, separate from account feedback.
    pub settings_warning: Option<String>,
    /// Active conversation preference, independent of verified credentials.
    pub choice: Option<crate::ChatChoice>,
    /// Providers authorized to receive project context for this session.
    pub shared: Vec<Provider>,
    /// Verified provider and model.
    pub active: Option<(Provider, String)>,
    /// Entries in the active project conversation.
    pub chat: Vec<Entry>,
    /// Estimate for the current draft and attachments.
    pub meter: Option<Meter>,
    /// Local context controls.
    pub preferences: Preferences,
    /// At most one compacted prefix per provider for this conversation.
    pub summaries: Vec<Summary>,
    /// Other recent conversations for this project.
    pub threads: Vec<String>,
    /// Provisional text currently being received.
    pub stream: String,
    /// Why the current connection changed.
    pub connection_reason: String,
    /// Local history could not be read or saved.
    pub history_warning: bool,
    /// Last verified credit summary.
    pub meshy: Option<String>,
    /// Version verified by the local probe.
    pub blender: Option<String>,
    /// Local character jobs and whether the textured source can be bound locally.
    pub characters: Vec<(String, bool)>,
    /// Play controls are currently bound to a character.
    pub controlling_player: bool,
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
    Usage,
    #[default]
    Scene,
    Meshy,
    Blender,
}

pub(crate) struct Assistant {
    profile_name: String,
    preview: uuid::Uuid,
    search: String,
    pub(super) rename: Option<(uuid::Uuid, String)>,
    pub(super) profile_models: Option<(uuid::Uuid, String, String)>,
    provider: Provider,
    model: String,
    endpoint: String,
    key: String,
    tab: Tool,
    pub(super) chat: chat::Composer,
    meshy_prompt: String,
    pub(super) request: Option<Request>,
    shape: &'static str,
    height: f32,
    ratio: f32,
}

impl Default for Assistant {
    fn default() -> Self {
        let provider = Provider::OpenAi;
        Self {
            profile_name: String::new(),
            preview: uuid::Uuid::new_v4(),
            search: String::new(),
            rename: None,
            profile_models: None,
            provider,
            model: String::new(),
            endpoint: provider.default_endpoint().into(),
            key: String::new(),
            tab: Tool::Scene,
            chat: chat::Composer::default(),
            meshy_prompt: String::new(),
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
        Button::new(RichText::new(text).color(theme().inset).strong())
            .fill(CYAN)
            .min_size(vec2(70., 28.)),
    )
    .clicked()
}

pub(super) fn heading(ui: &Ui, text: &str, size: f32) -> RichText {
    RichText::new(text)
        .font(FontId::new(
            size,
            TextStyle::Heading.resolve(ui.style()).family,
        ))
        .color(theme().text)
}

impl Tool {
    fn title(self) -> &'static str {
        match self {
            Self::Usage => tr("Usage & accounts", "Kullanım ve hesaplar"),
            Self::Scene => tr("Add profile", "Profil ekle"),
            Self::Meshy => "Meshy",
            Self::Blender => "Blender",
        }
    }
}

fn tabs(ui: &mut Ui, current: &mut Tool) {
    let tabs = [
        (Tool::Usage, Icon::Users),
        (Tool::Scene, Icon::Plus),
        (Tool::Meshy, Icon::Primitive(rengine_core::Shape::Cube)),
        (Tool::Blender, Icon::Transform),
    ];
    if ui.available_width() < 560. {
        ComboBox::from_id_salt("connection-page")
            .width(ui.available_width())
            .selected_text(current.title())
            .show_ui(ui, |ui| {
                for (id, _) in tabs {
                    ui.selectable_value(current, id, id.title());
                }
            });
        return;
    }
    let bar = row(ui, 42.);
    line(ui.painter(), bar, bar.bottom());
    let mut x = bar.left();
    for (id, symbol) in tabs {
        let title = id.title();
        let font = FontId::proportional(15.);
        let width = ui
            .painter()
            .layout_no_wrap(title.into(), font.clone(), theme().text)
            .size()
            .x
            + 50.;
        let rect = Rect::from_min_size(pos2(x, bar.top()), vec2(width, bar.height()));
        let hit = click(ui, rect, id as u8);
        if hit.clicked() {
            *current = id;
        }
        let selected = *current == id;
        hit.widget_info(|| {
            egui::WidgetInfo::selected(
                egui::WidgetType::SelectableLabel,
                ui.is_enabled(),
                selected,
                title,
            )
        });
        let painter = ui.painter();
        let color = if selected {
            CYAN
        } else if hit.hovered() {
            theme().text
        } else {
            theme().mid
        };
        if hit.hovered() || hit.has_focus() {
            painter.rect_filled(rect.shrink(2.), 6, HOVER);
        }
        if selected {
            painter.hline(rect.x_range(), rect.bottom() - 1., (2., CYAN));
        }
        icon(
            painter,
            rect.left_center() + vec2(19., 0.),
            18.,
            symbol,
            color,
        );
        painter.text(
            rect.left_center() + vec2(36., 0.),
            Align2::LEFT_CENTER,
            title,
            font,
            color,
        );
        x += width + 6.;
    }
}

impl Panels {
    /// Take the pending intent once even if egui discarded a layout pass.
    pub fn take_request(&mut self) -> Option<Request> {
        self.ai.request.take()
    }

    /// Show the setup of a built-in skill: Meshy, or Blender.
    pub(crate) fn open_tool(&mut self, ctx: &egui::Context, meshy: bool) {
        self.ai.skill_tab(ctx);
        if !meshy {
            self.ai.tab = Tool::Blender;
        }
        self.dialog = Some(Dialog::Account);
    }
}

impl Assistant {
    pub(super) fn usage_tab(&mut self, ctx: &egui::Context) {
        self.clear_key(ctx);
        self.tab = Tool::Usage;
    }
    pub(super) fn skill_tab(&mut self, ctx: &egui::Context) {
        self.clear_key(ctx);
        self.tab = Tool::Meshy;
    }

    pub(super) fn prepare_account(&mut self, ctx: &egui::Context, c: crate::ChatChoice) {
        self.clear_key(ctx);
        self.tab = Tool::Scene;
        if self.provider != c.provider {
            self.endpoint = c.provider.default_endpoint().into();
        }
        if c.provider == Provider::Codex {
            self.provider = Provider::OpenAi;
            self.endpoint = self.provider.default_endpoint().into();
            self.model.clear();
        } else {
            self.provider = c.provider;
            self.model = c.model;
        }
    }

    pub(super) fn clear_key(&mut self, ctx: &egui::Context) {
        self.preview = uuid::Uuid::new_v4();
        self.search.clear();
        self.key.zeroize();
        ctx.data_mut(|data| {
            data.remove::<egui::text_edit::TextEditState>(egui::Id::new("provider_secret"))
        });
    }

    pub(super) fn accounts(
        &mut self,
        ui: &mut Ui,
        model: &PanelModel<'_>,
        logo: Option<&egui::TextureHandle>,
    ) {
        let view = model.assistant;
        let screen = ui.ctx().content_rect().size();
        let width = (screen.x - 68.).clamp(230., 800.);
        ui.set_width(width);
        // Size the scroll area from the screen, independent of the previous tab's content.
        ui.set_max_height(screen.y);
        ui.spacing_mut().scroll.dormant_handle_opacity = 0.65;
        crate::hub::typography(ui);
        for style in [TextStyle::Body, TextStyle::Button] {
            ui.style_mut()
                .text_styles
                .insert(style, FontId::proportional(15.));
        }
        ui.visuals_mut().weak_text_color = Some(theme().mid);
        ui.spacing_mut().button_padding = vec2(12., 6.);
        ui.spacing_mut().interact_size.y = 32.;
        ui.spacing_mut().item_spacing = vec2(9., 9.);
        let r = row(ui, 32.);
        let mut start = r.left_center();
        if width >= 300.
            && let Some(logo) = logo
        {
            ui.painter().image(
                logo.id(),
                Rect::from_center_size(start + vec2(15., 0.), vec2(30., 30.)),
                Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
                Color32::WHITE,
            );
            start.x += 41.;
        }
        ui.painter().text(
            start,
            Align2::LEFT_CENTER,
            tr("Accounts & tools", "Hesaplar ve araçlar"),
            FontId::new(
                if width < 300. { 19. } else { 23. },
                TextStyle::Heading.resolve(ui.style()).family,
            ),
            theme().text,
        );
        if button(
            ui,
            Rect::from_center_size(r.right_center() - vec2(16., 0.), vec2(32., 32.)),
            "dismiss",
            Icon::Close,
            "",
            false,
        )
        .on_hover_text(tr("Close (Esc)", "Kapat (Esc)"))
        .clicked()
        {
            ui.close();
        }

        let old = self.tab;
        tabs(ui, &mut self.tab);
        if old != self.tab {
            self.clear_key(ui.ctx());
        }
        let footer = if width < 530. || view.busy || view.account_feedback {
            84.
        } else {
            58.
        };
        let height = (screen.y - 174. - footer).clamp(84., 535.);
        let editable = !model.playing && !view.busy && view.review.is_none();
        let comparing = self.tab == Tool::Usage && view.accounts.rows.len() > 1;
        ScrollArea::vertical()
            .id_salt(("connections", self.tab as u8))
            .max_height(height)
            .auto_shrink([false, !comparing])
            .show(ui, |ui| {
                ui.set_width(ui.available_width() - 10.);
                ui.set_min_height(height.min(145.));
                ui.add_space(6.);
                ui.add_enabled_ui(editable, |ui| match self.tab {
                    Tool::Usage => self.usage(ui, view),
                    Tool::Scene => self.provider_form(ui, view),
                    Tool::Meshy if !view.settings.user.meshy => {
                        ui.weak(tr(
                            "Meshy is disabled in Settings.",
                            "Meshy ayarlardan kapatıldı.",
                        ));
                        if view.meshy.is_some()
                            && ui
                                .button(tr("Disconnect Meshy", "Meshy bağlantısını kes"))
                                .clicked()
                        {
                            self.request = Some(Request::MeshyForget);
                        }
                    }
                    Tool::Blender if !view.settings.user.blender => {
                        ui.weak(tr(
                            "Blender is disabled in Settings.",
                            "Blender ayarlardan kapatıldı.",
                        ));
                    }
                    Tool::Meshy => {
                        self.meshy_form(ui, view, model.home.screen == crate::hub::Screen::Editor)
                    }
                    Tool::Blender => self.blender_form(ui, view),
                });
                ui.add_space(9.);
            });
        self.connection_footer(ui, model);
    }

    fn connection_footer(&mut self, ui: &mut Ui, model: &PanelModel<'_>) {
        let view = model.assistant;
        ui.separator();
        if model.playing {
            ui.weak(tr(
                "Stop the playtest to manage connections.",
                "Bağlantıları yönetmek için oyun testini durdurun.",
            ));
        } else if view.review.is_some() {
            ui.weak(tr(
                "Finish or discard the current review first.",
                "Önce mevcut incelemeyi bitirin veya iptal edin.",
            ));
        } else if view.busy || (view.account_feedback && !view.message.is_empty()) {
            ui.horizontal_top(|ui| {
                if view.busy {
                    ui.spinner();
                    let cancel = if view.tracking {
                        tr("Stop tracking", "Takibi durdur")
                    } else {
                        tr("Cancel", "İptal")
                    };
                    if ui.button(cancel).clicked() {
                        self.request = Some(Request::Cancel);
                    }
                }
                let text = crate::locale::feedback(&view.message);
                let color = if view.error { RED } else { theme().mid };
                ScrollArea::vertical()
                    .id_salt("connection-feedback")
                    .min_scrolled_height(20.)
                    .max_height(54.)
                    .show(ui, |ui| {
                        ui.set_width((ui.available_width() - 9.).max(1.));
                        ui.add(egui::Label::new(RichText::new(text.as_ref()).color(color)).wrap());
                    });
            });
        } else {
            let note = match self.tab {
                Tool::Usage if !view.accounts.rows.is_empty() => tr(
                    "Bars show remaining quota. All times are local.",
                    "Çubuklar kalan kotayı gösterir. Saatler yereldir.",
                ),
                Tool::Meshy => tr(
                    "Checking your balance is free. Generation and texturing use credits. Downloads can count toward your plan.",
                    "Bakiye kontrolü ücretsizdir. Üretim ve doku ekleme kredi harcar. İndirmeler kotanızdan düşebilir.",
                ),
                Tool::Blender => tr(
                    "The open Blender document stays untouched.",
                    "Blender’da açık olan belgeniz değişmez.",
                ),
                _ => tr(
                    "Accounts stay on this device. Never paste credentials into chat.",
                    "Hesaplar bu cihazda saklanır. Parolanızı veya API anahtarınızı sohbette paylaşmayın.",
                ),
            };
            ui.label(RichText::new(note).color(theme().mid).size(14.));
        }
    }

    fn blender_form(&mut self, ui: &mut Ui, view: &AssistantView) {
        ui.label(heading(
            ui,
            tr("Local Blender workspace", "Yerel Blender çalışma alanı"),
            20.,
        ));
        ui.weak(tr(
            "Create a mesh or optimize a copy of the selected object.",
            "Yeni bir model oluşturun veya seçili nesnenin bir kopyasını iyileştirin.",
        ));
        if let Some(version) = &view.blender {
            ui.colored_label(CYAN, version);
        }
        ui.horizontal(|ui| {
            if ui
                .button(tr("Check installation", "Kurulumu denetle"))
                .clicked()
            {
                self.request = Some(Request::CheckBlender);
            }
        });
        ui.separator();
        ui.label(heading(ui, tr("Model settings", "Model ayarları"), 18.));
        ui.horizontal_wrapped(|ui| {
            ui.label(tr("Shape", "Şekil"));
            ComboBox::from_id_salt("model_shape")
                .width(145.)
                .selected_text(crate::locale::blender_shape(self.shape))
                .show_ui(ui, |ui| {
                    ui.selectable_value(
                        &mut self.shape,
                        "selected",
                        crate::locale::blender_shape("selected"),
                    );
                    for &shape in blender::SHAPES {
                        ui.selectable_value(
                            &mut self.shape,
                            shape,
                            crate::locale::blender_shape(shape),
                        );
                    }
                });
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(tr("Target height", "Hedef yükseklik"));
            ui.add(
                egui::DragValue::new(&mut self.height)
                    .range(0.01..=1000.)
                    .speed(0.02)
                    .suffix(" m"),
            )
            .on_hover_text(tr("Target height", "Hedef yükseklik"));
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(tr("Triangle ratio to keep", "Korunacak üçgen oranı"));
            ui.add(
                egui::DragValue::new(&mut self.ratio)
                    .range(0.01..=1.)
                    .speed(0.01),
            )
            .on_hover_text(tr(
                "Fraction of triangles to retain",
                "Korunacak üçgenlerin oranı",
            ));
        });
        ui.add_space(6.);
        if primary(ui, tr("Preview", "Önizleme"), true) {
            self.request = Some(Request::Blender(self.shape.into(), self.height, self.ratio));
            ui.close();
        }
    }

    fn new_name(&self, v: &AssistantView, provider: Provider) -> String {
        if self.tab == Tool::Scene && !self.profile_name.trim().is_empty() {
            return self.profile_name.trim().into();
        }
        let base = match provider {
            Provider::Codex => "ChatGPT",
            Provider::Anthropic => "Claude",
            Provider::Compatible => "Compatible",
            _ => provider.label(),
        };
        let mut n = 1;
        loop {
            let name = format!("{base} {n}");
            if !v
                .accounts
                .rows
                .iter()
                .any(|p| p.name.eq_ignore_ascii_case(&name))
            {
                return name;
            }
            n += 1;
        }
    }

    pub(super) fn sign_in_buttons(&mut self, ui: &mut Ui, v: &AssistantView) {
        ui.horizontal_wrapped(|ui| {
            for (p, label) in [
                (
                    Provider::Codex,
                    tr("Sign in with ChatGPT", "ChatGPT ile giriş yap"),
                ),
                (
                    Provider::OpenRouter,
                    tr("Sign in with OpenRouter", "OpenRouter ile giriş yap"),
                ),
            ] {
                let name = self.new_name(v, p);
                let valid = crate::accounts::valid_name(&name)
                    && !v
                        .accounts
                        .rows
                        .iter()
                        .any(|r| r.name.eq_ignore_ascii_case(&name));
                let clicked = if p == Provider::Codex {
                    primary(ui, label, valid)
                } else {
                    ui.add_enabled(valid, Button::new(label).min_size(vec2(70., 28.)))
                        .clicked()
                };
                if clicked {
                    self.request =
                        Some(Request::Profiles(crate::accounts::Command::Login(p, name)));
                    self.profile_name.clear();
                    self.usage_tab(ui.ctx());
                }
            }
        });
        ui.weak(tr("ChatGPT uses Codex CLI. OpenRouter authorizes a key in your browser. Signing in sends no chat.","ChatGPT, Codex CLI kullanır. OpenRouter tarayıcıda bir anahtarı yetkilendirir. Girişte mesaj gönderilmez."));
    }
    fn provider_form(&mut self, ui: &mut Ui, v: &AssistantView) {
        if let Some((p, m)) = &v.active {
            ui.colored_label(
                CYAN,
                format!("{}    {}  /  {m}", tr("Active", "Etkin"), p.label()),
            );
        }
        ui.label(tr("Profile name · optional", "Profil adı · isteğe bağlı"));
        ui.add(
            TextEdit::singleline(&mut self.profile_name)
                .margin(egui::Margin::symmetric(9, 7))
                .char_limit(40)
                .desired_width(f32::INFINITY)
                .hint_text(tr("e.g. Design team", "Örn. Tasarım ekibi")),
        );
        self.sign_in_buttons(ui, v);
        ui.separator();
        ui.label(heading(
            ui,
            tr("API key or local server", "API anahtarı veya yerel sunucu"),
            18.,
        ));
        let old = self.provider;
        let provider_and_model = |ui: &mut Ui| {
            ComboBox::from_id_salt("provider")
                .width(154.)
                .selected_text(self.provider.label())
                .show_ui(ui, |ui| {
                    for p in provider::ALL {
                        ui.selectable_value(&mut self.provider, p, p.label());
                    }
                });
            if old != self.provider {
                self.model.clear();
                self.endpoint = self.provider.default_endpoint().into();
                self.clear_key(ui.ctx());
            }
            ui.add(
                TextEdit::singleline(&mut self.model)
                    .margin(egui::Margin::symmetric(9, 7))
                    .hint_text(tr("Model ID", "Model kimliği"))
                    .char_limit(192)
                    .desired_width(f32::INFINITY),
            );
        };
        if ui.available_width() < 400. {
            ui.vertical(provider_and_model);
        } else {
            ui.horizontal(provider_and_model);
        }
        if matches!(self.provider, Provider::Compatible | Provider::Ollama) {
            ui.label(tr("API base URL", "API temel adresi"));
            if ui
                .add(
                    TextEdit::singleline(&mut self.endpoint)
                        .margin(egui::Margin::symmetric(9, 7))
                        .desired_width(f32::INFINITY)
                        .char_limit(512),
                )
                .changed()
            {
                self.clear_key(ui.ctx())
            }
        }
        if self.provider == Provider::Anthropic {
            ui.weak(tr("Claude uses a Claude Console API key. Claude.ai subscription sign-in requires Anthropic approval.","Claude için Claude Console API anahtarı kullanılır. Claude.ai aboneliğiyle giriş Anthropic onayı gerektirir."));
        }
        let local = matches!(self.provider, Provider::Compatible | Provider::Ollama);
        ui.label(tr("API key", "API anahtarı"));
        if ui
            .add(
                TextEdit::singleline(&mut self.key)
                    .margin(egui::Margin::symmetric(9, 7))
                    .id(egui::Id::new("provider_secret"))
                    .desired_width(f32::INFINITY)
                    .char_limit(1536)
                    .password(true)
                    .hint_text(if local {
                        tr(
                            "Optional for local servers",
                            "Yerel sunucularda isteğe bağlı",
                        )
                    } else {
                        tr("Required for API access", "API bağlantısı için gerekli")
                    }),
            )
            .changed()
        {
            self.preview = uuid::Uuid::new_v4();
            self.search.clear();
        }
        let name = self.new_name(v, self.provider);
        let valid_name = crate::accounts::valid_name(&name)
            && !v
                .accounts
                .rows
                .iter()
                .any(|r| r.name.eq_ignore_ascii_case(&name));
        let ready = local || !self.key.trim().is_empty();
        if !valid_name {
            ui.colored_label(
                RED,
                tr(
                    "Choose a unique profile name.",
                    "Benzersiz bir profil adı seçin.",
                ),
            );
        }
        if let Some((id, ids)) = &v.accounts.preview
            && *id == self.preview
        {
            crate::preferences::model_list(ui, ids, &mut self.model, &mut self.search, true);
        }
        ui.weak(tr("Load the account's models or enter an exact ID. API keys are saved in the OS credential store.","Hesabın modellerini yükleyin veya model kimliğini yazın. API anahtarları sistemin güvenli deposuna kaydedilir."));
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(ready, Button::new(tr("Load models", "Modelleri yükle")))
                .clicked()
            {
                self.request = Some(Request::Discover(
                    self.preview,
                    Account {
                        provider: self.provider,
                        model: String::new(),
                        endpoint: self.endpoint.trim().into(),
                        key: self.key.trim().into(),
                    },
                ));
            }
            if primary(
                ui,
                tr("Test & save", "Test et ve kaydet"),
                ready && crate::safe_model_id(self.model.trim()) && valid_name,
            ) {
                self.request = Some(Request::Connect(
                    name,
                    Account {
                        provider: self.provider,
                        model: self.model.trim().into(),
                        endpoint: self.endpoint.trim().into(),
                        key: self.key.trim().into(),
                    },
                ));
                self.profile_name.clear();
                self.usage_tab(ui.ctx());
            }
            if ui
                .button(tr("Use saved", "Kayıtlı hesabı kullan"))
                .clicked()
            {
                self.request = Some(if self.model.trim().is_empty() {
                    Request::Check(self.provider)
                } else {
                    Request::UseSaved(self.provider, self.model.trim().into())
                });
                self.clear_key(ui.ctx());
            }
            if ui
                .button(tr("Forget original", "İlk kaydı unut"))
                .on_hover_text(tr(
                    "Remove the original single-account credential only",
                    "Yalnızca eski tek hesap kaydını kaldır",
                ))
                .clicked()
            {
                self.request = Some(Request::Forget(self.provider));
                self.clear_key(ui.ctx());
            }
        });
        ui.weak(tr("Chat shares recent turns from this provider and your attached context. Sent conversations are saved locally.", "Bu sağlayıcıyla yaptığınız son yazışmalar ve eklediğiniz bağlam modele iletilir. Gönderilen konuşmalar cihazda saklanır."));
    }

    fn meshy_form(&mut self, ui: &mut Ui, v: &AssistantView, editor: bool) {
        ui.label(heading(ui, "Meshy 3D", 20.));
        if let Some(summary) = &v.meshy {
            ui.colored_label(CYAN, crate::locale::meshy_balance(summary));
        } else {
            ui.label(tr(
                "Sign in on Meshy's website and approve REngine. No API key required.",
                "Meshy sitesinde oturum açıp REngine’e izin verin. API anahtarı gerekmez.",
            ));
        }
        ui.horizontal_wrapped(|ui| {
            if v.meshy.is_none() && primary(ui, tr("Connect Meshy", "Meshy’ye bağlan"), true) {
                self.request = Some(Request::MeshyConnect);
            }
            if ui
                .button(if v.meshy.is_some() {
                    tr("Refresh balance", "Bakiyeyi yenile")
                } else {
                    tr("Use saved", "Kayıtlı hesabı kullan")
                })
                .clicked()
            {
                self.request = Some(Request::MeshyCheck);
            }
            if ui.button(tr("Disconnect", "Bağlantıyı kes")).clicked() {
                self.request = Some(Request::MeshyForget);
            }
        });
        if editor && v.meshy.is_some() {
            ui.separator();
            ui.label(heading(ui, tr("Create a model", "Model oluştur"), 18.));
            ui.add(
                TextEdit::singleline(&mut self.meshy_prompt)
                    .margin(egui::Margin::symmetric(9, 7))
                    .desired_width(f32::INFINITY)
                    .char_limit(600)
                    .hint_text(tr(
                        "Describe a new 3D model…",
                        "Yeni bir 3B model tarif edin…",
                    )),
            );
            ui.horizontal_wrapped(|ui| {
                if primary(
                    ui,
                    tr("Review new model", "Yeni modeli incele"),
                    !self.meshy_prompt.trim().is_empty(),
                ) {
                    self.request = Some(Request::Generate(self.meshy_prompt.trim().into()));
                    ui.close();
                }
                if ui.button(tr("My models", "Modellerim")).clicked() {
                    self.request = Some(Request::Library);
                }
                if v.ready && ui.button(tr("Download GLB", "GLB indir")).clicked() {
                    self.request = Some(Request::Download);
                    ui.close();
                }
                if v.can_refine && ui.button(tr("Add textures", "Doku ekle")).clicked() {
                    self.request = Some(Request::Refine);
                    ui.close();
                }
                if v.resumable
                    && ui
                        .button(tr("Resume tracking", "Takibe devam et"))
                        .clicked()
                {
                    self.request = Some(Request::Track);
                    ui.close();
                }
                if v.retry
                    && ui
                        .button(tr("Review retry", "Yeniden denemeyi incele"))
                        .clicked()
                {
                    self.request = Some(Request::Retry);
                    ui.close();
                }
            });
            for (i, name) in v.library.iter().enumerate() {
                ui.horizontal(|ui| {
                    if ui.button(tr("Import", "İçe aktar")).clicked() {
                        self.request = Some(Request::Import(i));
                        ui.close();
                    }
                    ui.add(egui::Label::new(name).truncate());
                });
            }
        }
        if !v.characters.is_empty() {
            ui.separator();
            ui.strong(tr("Saved characters", "Kayıtlı karakterler"));
            for (i, (label, local)) in v.characters.iter().enumerate() {
                ui.horizontal(|ui|{
                    if ui.button(tr("Resume", "Devam et")).clicked() {
                        self.request=Some(Request::Character(i,false));
                        ui.close();
                    }
                    if *local && ui.button(tr("Local rig", "Yerel iskelet")).on_hover_text(tr("Use the textured model and an in-engine A-pose skeleton. Download allowance may apply.", "Dokulu modeli motorun A pozundaki iskeletiyle kullanır. İndirme hakkınızdan düşebilir.")).clicked() {
                        self.request=Some(Request::Character(i,true));
                        ui.close();
                    }
                    ui.add(egui::Label::new(label).truncate()).on_hover_text(label);
                });
            }
        }
    }
}
