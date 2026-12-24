//! Per-conversation model selection and the local settings editor.
use crate::{
    AssistantView, PanelModel, Panels, ProjectSettings, Request, Settings, controls::*,
    panels::Dialog,
};
use egui::{Button, ComboBox, Rect, RichText, ScrollArea, TextEdit, Ui, vec2};
use rengine_ai::provider::{
    self, Provider,
    context::Window,
    reasoning::{self, Effort},
};
use serde::{Deserialize, Serialize};

/// An explicit conversation override, independent of login state.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct ChatChoice {
    /// Destination for this conversation.
    pub provider: Provider,
    /// Exact API model identifier, never a credential.
    pub model: String,
    /// Reasoning parameter for the next request.
    pub effort: Effort,
}

impl ChatChoice {
    /// Use the project defaults for a conversation without an override.
    pub fn from_project(p: &ProjectSettings) -> Self {
        Self {
            provider: p.provider,
            model: p.model.clone(),
            effort: p.effort,
        }
    }

    /// Only expose options supported by the current endpoint and tool mode.
    pub fn supports(&self, effort: Effort, tools: bool) -> bool {
        reasoning::supported(self.provider, &self.model).contains(&effort)
            && (!tools
                || reasoning::text_only(self.provider, &self.model)
                || !reasoning::requires_text_only(self.provider, &self.model, effort))
    }
}

impl AssistantView {
    /// Effective model even before a saved connection has been verified.
    pub fn desired(&self) -> ChatChoice {
        let mut c = self
            .choice
            .clone()
            .unwrap_or_else(|| ChatChoice::from_project(&self.settings.project));
        if let Some((p, m)) = &self.active
            && (*p, &c.model) != (c.provider, m)
        {
            c = ChatChoice {
                provider: *p,
                model: m.clone(),
                effort: Effort::Auto,
            };
        }
        c
    }
}

fn level(e: Effort) -> &'static str {
    tr(
        e.label(),
        match e {
            Effort::Auto => "Otomatik",
            Effort::Low => "Düşük",
            Effort::Medium => "Normal",
            Effort::High => "Yüksek",
            Effort::Ultra => "Ultra",
        },
    )
}

fn caution() -> &'static str {
    tr(
        "Higher levels may take longer and use more quota.",
        "Yüksek seviyeler daha uzun sürebilir ve daha fazla kota kullanabilir.",
    )
}

pub(crate) fn effort_picker(ui: &mut Ui, choice: &mut ChatChoice, tools: bool, compact: bool) {
    let modes = reasoning::supported(choice.provider, &choice.model);
    let title = tr("Thinking level", "Düşünme seviyesi");
    if !choice.supports(choice.effort, tools) {
        choice.effort = Effort::Auto;
    }
    if !modes
        .iter()
        .any(|e| *e != Effort::Auto && choice.supports(*e, tools))
    {
        let info = if modes.len() > 1 {
            tr(
                "Only the default is available with tools. Disable AI tools to select a level.",
                "Araçlarla yalnızca varsayılan kullanılabilir. Seviye seçmek için YZ araçlarını kapatın.",
            )
        } else {
            tr(
                "No verified thinking control for this model and endpoint.",
                "Bu model ve bağlantı için doğrulanmış bir düşünme ayarı yok.",
            )
        };
        if compact {
            ui.weak(tr("Level —", "Seviye —")).on_hover_text(info);
        } else {
            ui.weak(info);
        }
        return;
    }
    let selected = if compact && ui.available_width() > 460. {
        format!("{}  ·  {}", tr("Thinking", "Düşünme"), level(choice.effort))
    } else {
        level(choice.effort).into()
    };
    ComboBox::from_id_salt("thinking-level")
        .height(330.)
        .width(if compact { 80. } else { 170. })
        .selected_text(RichText::new(selected).color(VIOLET))
        .show_ui(ui, |ui| {
            ui.set_width(255.);
            ui.strong(title);
            for &e in modes {
                if choice.supports(e, tools) {
                    ui.selectable_value(&mut choice.effort, e, level(e));
                }
            }
            ui.separator();
            for text in [
                tr(
                    "Auto uses the provider default.",
                    "Otomatik, sağlayıcının varsayılanını kullanır.",
                ),
                caution(),
            ] {
                ui.add(egui::Label::new(RichText::new(text).size(12.).color(theme().mid)).wrap());
            }
        })
        .response
        .on_hover_text(format!("{title}\n{}", caution()));
    if !compact {
        ui.weak(caution());
    }
}

pub(crate) fn model_list(
    ui: &mut Ui,
    ids: &[String],
    m: &mut String,
    search: &mut String,
    inline: bool,
) {
    ui.add(
        TextEdit::singleline(search)
            .hint_text(tr("Search models…", "Model ara…"))
            .char_limit(100)
            .desired_width(f32::INFINITY),
    );
    let filter = search.to_ascii_lowercase();
    let filtered: Vec<_> = ids
        .iter()
        .filter(|id| filter.is_empty() || id.to_ascii_lowercase().contains(&filter))
        .collect();
    if filtered.is_empty() {
        ui.weak(tr("No matches", "Eşleşme yok"));
        return;
    }
    ScrollArea::vertical()
        .id_salt("profile_model_list")
        .max_height(if inline { 92. } else { 152. })
        .show_rows(
            ui,
            ui.spacing().interact_size.y,
            filtered.len(),
            |ui, range| {
                for &id in &filtered[range] {
                    if ui
                        .add(egui::Button::selectable(m == id, id.as_str()).truncate())
                        .on_hover_text(id)
                        .clicked()
                    {
                        m.clone_from(id);
                        search.clear();
                    }
                }
            },
        );
}

pub(crate) fn model_fields(
    ui: &mut Ui,
    p: &mut Provider,
    m: &mut String,
    inline: bool,
    v: &AssistantView,
    search: &mut String,
    request: &mut Option<Request>,
) {
    let providers = std::iter::once(Provider::Codex).chain(provider::ALL);
    let before = *p;
    if inline {
        ui.horizontal_wrapped(|ui| {
            for slot in providers {
                ui.selectable_value(p, slot, slot.label());
            }
        });
    } else {
        ComboBox::from_id_salt("model-provider")
            .width(170.)
            .selected_text(p.label())
            .show_ui(ui, |ui| {
                for slot in providers {
                    ui.selectable_value(p, slot, slot.label());
                }
            });
    }
    let accounts = &v.accounts;
    let row = accounts.source(*p);
    if *p != before {
        search.clear();
        *m = row.map_or_else(|| p.default_model().to_owned(), |r| r.model.clone());
    }
    ui.add(
        TextEdit::singleline(m)
            .margin(if inline {
                egui::Margin::symmetric(4, 2)
            } else {
                egui::Margin::symmetric(10, 8)
            })
            .desired_width(f32::INFINITY)
            .char_limit(160)
            .hint_text(tr("Model ID", "Model kimliği")),
    );
    if let Some(row) = row {
        let cache = accounts.catalogs.get(&row.id);
        let loading = cache.is_none_or(|c| c.loading);
        let ids = cache.map_or(&[][..], |c| c.ids.as_slice());
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new(format!(
                    "{}  ·  {} {}",
                    row.name,
                    ids.len(),
                    tr("models", "model")
                ))
                .color(CYAN),
            )
            .on_hover_text(tr(
                "A listed model may not support chat or tools.",
                "Listelenen her model sohbet veya araç desteği sunmayabilir.",
            ));
            if loading {
                ui.spinner();
            }
            if ui
                .add_enabled(!loading, Button::new(tr("Refresh", "Yenile")))
                .clicked()
                || (cache.is_none() && request.is_none())
            {
                *request = Some(Request::Profiles(crate::accounts::Command::Models(row.id)));
            }
        });
        if cache.is_some_and(|c| c.failed && !loading) {
            ui.weak(if ids.is_empty() {
                tr(
                    "List unavailable. Enter a model ID or retry.",
                    "Liste alınamadı. Model kimliğini girin veya tekrar deneyin.",
                )
            } else {
                tr(
                    "Refresh failed. Showing previous results.",
                    "Yenileme başarısız. Önceki liste gösteriliyor.",
                )
            });
        }
        if !ids.is_empty() {
            ui.push_id(row.id, |ui| model_list(ui, ids, m, search, inline));
        }
    } else if accounts.rows.iter().any(|r| r.provider == *p) {
        ui.weak(tr(
            "Select a profile in Usage & accounts to see its models.",
            "Modelleri görmek için Kullanım ve hesaplar bölümünden profil seçin.",
        ));
    } else {
        ui.weak(tr(
            "Connect an account to load its models.",
            "Modelleri yüklemek için hesap bağlayın.",
        ));
    }
    if reasoning::text_only(*p, m) {
        ui.colored_label(
            VIOLET,
            tr(
                "Text only on this endpoint. Scene tools are unavailable.",
                "Bu bağlantıda yalnızca metin destekleniyor. Sahne araçları kullanılamaz.",
            ),
        );
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Tab {
    #[default]
    General,
    Graphics,
    Chat,
    Context,
    Tools,
    Project,
    Accounts,
}
impl Tab {
    fn label(self) -> &'static str {
        match self {
            Self::General => tr("General", "Genel"),
            Self::Graphics => tr("Graphics", "Grafik"),
            Self::Chat => tr("Chat", "Sohbet"),
            Self::Context => tr("Context", "Bağlam"),
            Self::Tools => tr("Skills & tools", "Beceriler ve araçlar"),
            Self::Project => tr("Project", "Proje"),
            Self::Accounts => tr("Accounts", "Hesaplar"),
        }
    }
}

#[derive(Default)]
pub(crate) struct Editor {
    tab: Tab,
    draft: Settings,
    search: String,
}

mod appearance;
pub(crate) use appearance::{choice, section, toggle};

impl Panels {
    pub(crate) fn open_settings(&mut self, view: &AssistantView) {
        self.prefs.search.clear();
        self.prefs.draft = view.settings.clone();
        self.dialog = Some(Dialog::Settings);
    }

    pub(crate) fn open_tool_settings(&mut self, view: &AssistantView) {
        self.open_settings(view);
        self.prefs.tab = Tab::Tools;
    }

    pub(crate) fn settings_button(&mut self, ui: &Ui, rect: Rect, model: &PanelModel<'_>) {
        let hit = click(ui, rect, "settings").on_hover_text(if model.playing {
            tr(
                "Stop Play to edit settings.",
                "Ayarları düzenlemek için oyunu durdurun.",
            )
        } else {
            tr("Settings   Ctrl+,", "Ayarlar   Ctrl+,")
        });
        let focus = !model.playing && (hit.hovered() || hit.has_focus());
        let p = ui.painter();
        let fg = if model.playing {
            theme().dim
        } else if focus {
            CYAN
        } else {
            theme().text
        };
        p.rect(
            rect,
            6,
            if focus { ACTIVE } else { theme().panel },
            (1., if focus { CYAN } else { theme().border }),
            egui::StrokeKind::Inside,
        );
        let center = rect.center();
        let outline = (0..8)
            .flat_map(|i| {
                [(0., 7.), (0.21, 7.), (0.31, 9.), (0.69, 9.), (0.79, 7.)].map(|(f, r)| {
                    center + egui::Vec2::angled((i as f32 + f) * std::f32::consts::FRAC_PI_4) * r
                })
            })
            .collect();
        p.add(egui::Shape::closed_line(outline, (1.4, fg)));
        p.circle_stroke(center, 3., (1.4, fg));
        if hit.clicked() && !model.playing {
            self.open_settings(model.assistant);
        }
    }

    fn preference_page(&mut self, ui: &mut Ui, model: &PanelModel<'_>) {
        let v = model.assistant;
        let draft = &mut self.prefs.draft;
        let u = &mut draft.user;
        let p = &mut draft.project;
        self.graphics.trial(ui, &model.home.graphics);
        match self.prefs.tab {
            Tab::General => {
                appearance::general(ui, u, self.hub.template_art(ui.ctx()));
            }
            Tab::Graphics => self.graphics.page(ui, &model.home.graphics),
            Tab::Chat => {
                section(ui, tr("Default model", "Varsayılan model"));
                if let Some((provider, model)) = &v.active
                    && (*provider, &p.model) != (p.provider, model)
                    && ui
                        .button(format!(
                            "{} · {} / {}",
                            tr("Use active model", "Etkin modeli kullan"),
                            provider.label(),
                            model
                        ))
                        .clicked()
                {
                    p.provider = *provider;
                    p.model.clone_from(model);
                    p.effort = Effort::Auto;
                    self.prefs.search.clear();
                }
                model_fields(
                    ui,
                    &mut p.provider,
                    &mut p.model,
                    false,
                    v,
                    &mut self.prefs.search,
                    &mut self.ai.request,
                );
                section(ui, tr("Thinking level", "Düşünme seviyesi"));
                let mut c = ChatChoice::from_project(p);
                effort_picker(ui, &mut c, u.allow_tools, false);
                p.effort = c.effort;
                ui.weak(tr(
                    "Applies to chats without an override. Connect the account separately.",
                    "Özel seçim yapılmamış sohbetlere uygulanır. Hesabı ayrıca bağlayın.",
                ));
                ui.separator();
                section(ui, tr("On this device", "Bu cihazda"));
                toggle(
                    ui,
                    &mut u.compact_chat,
                    tr("Compact message spacing", "Sohbet iletilerini sık göster"),
                );
            }
            Tab::Context => {
                let w = Window::for_model(
                    p.provider,
                    &p.model,
                    v.preferences.limit(p.provider, &p.model),
                );
                ui.label(format!(
                    "{}   /   {}     ·     {} {}",
                    p.provider.label(),
                    p.model,
                    w.total,
                    tr("tokens", "token")
                ));
                if w.custom {
                    ui.weak(tr(
                        "Local estimate. Edit the model limit in the chat context meter.",
                        "Yerel tahmin. Model sınırını sohbet bağlam çubuğundan düzenleyin.",
                    ));
                }
                section(ui, tr("Reply budget", "Yanıt kapasitesi"));
                let mut custom = p.reply.is_some();
                if toggle(
                    ui,
                    &mut custom,
                    tr("Custom reply buffer", "Yanıt için özel alan ayır"),
                ) {
                    p.reply = custom.then_some(w.reply.max(256));
                }
                if let Some(n) = &mut p.reply {
                    ui.add(
                        egui::Slider::new(n, 256..=(w.total / 2).min(8192))
                            .suffix(tr(" tokens", " token")),
                    );
                }
                let effective = w.with_reply(p.reply);
                let meter = row(ui, 7.);
                ui.painter().rect_filled(meter, 3, VIOLET);
                let mut input = meter;
                input.set_width(
                    meter.width() * effective.capacity() as f32 / effective.total.max(1) as f32,
                );
                ui.painter().rect_filled(input, 3, CYAN);
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(
                        CYAN,
                        format!("{}   {}", tr("Input", "Girdi"), effective.capacity()),
                    );
                    ui.add_space(10.);
                    ui.colored_label(
                        VIOLET,
                        format!("{}   {}", tr("Reply", "Yanıt"), effective.reply),
                    );
                });
                ui.separator();
                toggle(ui, &mut p.auto, tr("Auto-compact", "Otomatik sıkıştır"));
                ui.label(tr("Compaction threshold", "Sıkıştırma eşiği"));
                ui.add(egui::Slider::new(&mut p.percent, 1..=effective.max_percent()).suffix("%"));
                ui.weak(tr(
                    "The effective threshold is limited by each model’s reply buffer.",
                    "Etkin eşik her modelin yanıt tamponuna göre sınırlandırılır.",
                ));
            }
            Tab::Tools => {
                section(ui, tr("Tool access", "Araç erişimi"));
                toggle(
                    ui,
                    &mut u.allow_tools,
                    tr(
                        "Allow AI to propose tool actions",
                        "YZ araç işlemleri önerebilsin",
                    ),
                );
                toggle(
                    ui,
                    &mut u.meshy,
                    tr(
                        "Meshy · models and playable characters",
                        "Meshy · modeller ve oynanabilir karakterler",
                    ),
                );
                toggle(
                    ui,
                    &mut u.blender,
                    tr("Blender · local generation", "Blender · yerel üretim"),
                );
                ui.separator();
                section(ui, tr("Skills of this project", "Bu projenin becerileri"));
                if crate::skills::settings_row(ui, &model.home.skills, *draft == v.settings) {
                    self.open_skills();
                    return;
                }
                ui.separator();
                section(ui, tr("Required approvals", "Zorunlu onaylar"));
                ui.weak(tr("Review scene edits before applying. Credit usage and downloads require confirmation. Manual tools remain available when AI suggestions are off.","Sahne değişiklikleri uygulanmadan önce incelenir. Kredi kullanımı ve indirme onay gerektirir. YZ önerileri kapalıyken araçlar elle kullanılabilir."));
                section(
                    ui,
                    tr(
                        "Project sharing this session",
                        "Bu oturumda proje paylaşımı",
                    ),
                );
                if v.shared.is_empty() {
                    ui.weak(tr(
                        "No provider authorized.",
                        "Henüz hiçbir sağlayıcı yetkili değil.",
                    ));
                }
                for &slot in &v.shared {
                    ui.horizontal(|ui| {
                        ui.label(slot.label());
                        if ui
                            .add_enabled(
                                !v.busy && v.review.is_none(),
                                Button::new(tr("Revoke now", "Şimdi kaldır")),
                            )
                            .clicked()
                        {
                            self.ai.request = Some(Request::RevokeShare(slot));
                        }
                    });
                }
            }
            Tab::Project => {
                section(ui, tr("3D viewport", "3B görünüm"));
                toggle(
                    ui,
                    &mut p.grid,
                    tr(
                        "Show grid on project open",
                        "Proje açıldığında ızgarayı göster",
                    ),
                );
                ui.separator();
                section(
                    ui,
                    tr("Default chat attachments", "Varsayılan sohbet ekleri"),
                );
                toggle(
                    ui,
                    &mut p.attach_scene,
                    tr("Include scene context", "Sahne bağlamını ekle"),
                );
                toggle(
                    ui,
                    &mut p.follow_selection,
                    tr("Follow the selected object", "Seçili nesneyi takip et"),
                );
                ui.weak(tr("Change the next message’s attachments in chat. Pinned references remain available.","Sonraki iletinin eklerini sohbetten değiştirebilirsiniz. Sabitlenen referanslar korunur."));
            }
            Tab::Accounts => {
                if *draft != v.settings {
                    ui.weak(tr(
                        "Save or cancel your changes first.",
                        "Önce değişiklikleri kaydedin veya iptal edin.",
                    ));
                } else {
                    ui.scope(|ui| {
                        ui.spacing_mut().item_spacing.y = 6.;
                        self.connections(ui, model);
                    });
                    ui.weak(tr(
                        "Keys stay in the operating system credential store.",
                        "Anahtarlar işletim sisteminin kimlik bilgileri deposunda tutulur.",
                    ));
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Blender");
                        ui.weak(if v.blender.is_some() {
                            tr("Ready", "Hazır")
                        } else {
                            tr("Not connected", "Bağlı değil")
                        });
                        if ui
                            .add_enabled(
                                !v.busy && v.review.is_none(),
                                Button::new(tr("Manage connections…", "Bağlantıları yönet…")),
                            )
                            .clicked()
                        {
                            self.ai.usage_tab(ui.ctx());
                            self.dialog = Some(Dialog::Account);
                        }
                    });
                }
            }
        }
    }
}
