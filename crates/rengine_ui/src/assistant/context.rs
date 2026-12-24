//! Local estimate of the next model request. Does not inspect account balances.
use super::*;
use egui::{Align, Align2, Color32, FontId, Layout, Popup, PopupCloseBehavior, Rect, Sense};
use provider::context::{Usage, Window};

/// Current statement of the projected request size.
pub struct Meter {
    /// Provider scope of this projection.
    pub provider: Provider,
    /// Active or preview model identifier.
    pub model: String,
    /// Validated model budget.
    pub window: Window,
    /// Approximate token breakdown.
    pub usage: Usage,
}

fn track(ui: &Ui, r: Rect, m: &Meter, color: Color32) {
    let p = ui.painter();
    let scale = r.width() / m.window.total as f32;
    p.rect_filled(r, 3, theme().field);
    let mut reply = r;
    reply.min.x = r.right() - m.window.reply as f32 * scale;
    p.rect_filled(reply, 3, VIOLET);
    let mut used = r;
    used.max.x = (r.left() + m.usage.used() as f32 * scale).clamp(r.left() + 1., r.right());
    p.rect_filled(used, 3, color);
}

pub(super) fn control(ui: &mut Ui, panels: &mut Panels, v: &AssistantView, free: bool) {
    let Some(m) = &v.meter else {
        ui.weak(tr("Context —", "Bağlam —")).on_hover_text(tr(
            "Context estimate unavailable",
            "Bağlam kullanım tahmini alınamadı",
        ));
        return;
    };
    let u = m.usage;
    let w = m.window;
    let prefs = &v.preferences;
    let percent = u.used() as f32 * 100. / w.total as f32;
    let available = w.capacity().saturating_sub(u.used());
    let tint = if u.used() > w.capacity() {
        RED
    } else if u.used() >= prefs.trigger(w) {
        Color32::from_rgb(255, 191, 103)
    } else {
        CYAN
    };
    let width = if ui.available_width() < 300. {
        78.
    } else {
        104.
    };
    let (rect, hit) = ui.allocate_exact_size(vec2(width, 27.), Sense::click());
    if hit.hovered() {
        ui.painter().rect_filled(rect, 5, HOVER);
    }
    let pos = rect.left_top() + vec2(4., 8.);
    ui.painter().text(
        pos,
        Align2::LEFT_CENTER,
        tr("Context", "Bağlam"),
        FontId::proportional(11.5),
        theme().mid,
    );
    let value = if percent > 100. {
        ">100%".to_owned()
    } else if percent < 1. {
        "<1%".to_owned()
    } else {
        format!("{percent:.0}%")
    };
    ui.painter().text(
        rect.right_top() + vec2(-4., 8.),
        Align2::RIGHT_CENTER,
        value,
        FontId::proportional(11.),
        tint,
    );
    track(
        ui,
        Rect::from_min_size(rect.left_top() + vec2(4., 19.), vec2(width - 8., 4.)),
        m,
        tint,
    );
    let hit = hit
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(format!(
            "{} ~{} / {} {} · {} {} · {} {}",
            tr("Estimated input", "Tahmini girdi"),
            u.used(),
            w.total,
            tr("tokens", "token"),
            available,
            tr("available", "kullanılabilir"),
            w.reply,
            tr("reserved for reply", "yanıt için ayrıldı")
        ));
    Popup::menu(&hit)
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            ui.set_width(328.);
            ui.spacing_mut().item_spacing.y = 5.;
            let screen = ui.ctx().content_rect();
            let height = (rect.top() - screen.top()).max(screen.bottom() - rect.bottom()) - 24.;
            let height = height.clamp(160., 530.);
            ui.set_max_height(height);
            ScrollArea::vertical().max_height(height).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.strong(tr("Context", "Bağlam"));
                    ui.colored_label(
                        tint,
                        format!("~{} / {}   ·   {percent:.1}%", u.used(), w.total),
                    );
                });
                ui.weak(format!(
                    "{}{} · {}",
                    if v.active.is_some() {
                        ""
                    } else {
                        tr("Preview · ", "Önizleme · ")
                    },
                    m.provider.label(),
                    m.model
                ));
                let (bar, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 7.), Sense::hover());
                track(ui, bar, m, tint);
                ui.horizontal(|ui| {
                    ui.colored_label(
                        CYAN,
                        format!("~{available} {}", tr("available", "kullanılabilir")),
                    );
                    ui.colored_label(
                        VIOLET,
                        format!("{} {}", w.reply, tr("reply buffer", "yanıt payı")),
                    );
                });
                ui.label(
                    RichText::new(tr(
                        "Estimated tokens · includes draft · separate from account quota",
                        "Tahmini token sayısı · taslak dâhil · hesap kotasından bağımsız",
                    ))
                    .size(11.)
                    .color(theme().dim),
                );
                if u.used() > w.capacity() {
                    ui.colored_label(
                        RED,
                        tr(
                            "Over input limit. Compact or reduce attachments.",
                            "Girdi sınırı aşıldı. Bağlamı sıkıştırın veya ekleri azaltın.",
                        ),
                    );
                }
                ui.separator();
                let mut auto = prefs.automatic;
                let mut threshold = prefs.percent.clamp(1, w.max_percent());
                let mut limit = prefs.limit(m.provider, &m.model);
                ui.add_enabled_ui(free, |ui| {
                    if w.custom {
                        let mut size = w.total;
                        ui.horizontal(|ui| {
                            ui.label(if limit.is_none() {
                                tr("Assumed window", "Tahmini sınır")
                            } else {
                                tr("Custom window", "Özel sınır")
                            });
                            if ui
                                .add(
                                    egui::DragValue::new(&mut size)
                                        .speed(256.)
                                        .range(1024..=2_000_000),
                                )
                                .changed()
                            {
                                limit = Some(size);
                            }
                        });
                        ui.weak(tr(
                            "Match this limit to your server configuration.",
                            "Bu sınırı sunucu ayarlarınıza göre belirleyin.",
                        ));
                    }
                    let max = Window::for_model(m.provider, &m.model, limit)
                        .with_reply(v.settings.project.reply)
                        .max_percent();
                    threshold = threshold.min(max);
                    ui.horizontal(|ui| {
                        crate::controls::tick(
                            ui,
                            &mut auto,
                            tr("Auto-compact", "Otomatik sıkıştır"),
                        );
                        ui.add(egui::Slider::new(&mut threshold, 1..=max).suffix("%"));
                    });
                    if auto != prefs.automatic
                        || threshold != prefs.percent.clamp(1, w.max_percent())
                        || limit != prefs.limit(m.provider, &m.model)
                    {
                        panels.ai.request = Some(Request::ContextPolicy(auto, threshold, limit));
                    }
                    ui.horizontal(|ui| {
                        if primary(ui, tr("Compact now", "Şimdi sıkıştır"), true) {
                            let (draft, attachments) = panels.context_input();
                            panels.ai.request =
                                Some(Request::Compact(draft.trim().into(), attachments.clone()));
                            ui.close();
                        }
                        ui.weak(tr("Local · full history kept", "Yerel · geçmiş korunur"));
                    });
                });
                ui.label(
                    RichText::new("/compact   /autocompact   /autocombact")
                        .size(12.)
                        .color(theme().mid),
                );
                ui.separator();
                ui.spacing_mut().interact_size.y = 17.;
                for (label, n) in [
                    (tr("Messages and draft", "İletiler ve taslak"), u.messages),
                    (tr("System instructions", "Sistem talimatları"), u.system),
                    (tr("Skill instructions", "Beceri talimatları"), u.skills),
                    (
                        &format!(
                            "{} · {} {}",
                            tr("Tool schemas", "Araç şemaları"),
                            u.loaded,
                            tr("loaded", "yüklü")
                        ),
                        u.schemas,
                    ),
                    (tr("Tool results", "Araç sonuçları"), u.results),
                    (
                        tr("Project, scene and summary", "Proje, sahne ve özet"),
                        u.project,
                    ),
                ] {
                    ui.horizontal(|ui| {
                        ui.label(label);
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.monospace(format!("~{n}"));
                        });
                    });
                }
                if let Some(s) = v.summaries.iter().find(|s| s.provider == m.provider) {
                    ui.separator();
                    let age = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_secs()
                        .saturating_sub(s.timestamp);
                    let when = match age {
                        0..60 => tr("just now", "az önce").to_owned(),
                        60..3600 => format!("{} {}", age / 60, tr("min ago", "dk önce")),
                        3600..86400 => format!("{} {}", age / 3600, tr("h ago", "sa önce")),
                        _ => format!("{} {}", age / 86400, tr("days ago", "gün önce")),
                    };
                    ui.label(format!(
                        "{} · {when} · {} {}",
                        if s.automatic {
                            tr("Auto", "Otomatik")
                        } else {
                            tr("Manual", "Elle")
                        },
                        s.covered,
                        tr("earlier entries", "önceki kayıt")
                    ));
                    ui.weak(format!(
                        "~{} {}",
                        s.remaining,
                        tr(
                            "available immediately after compaction",
                            "sıkıştırma sonrası kullanılabilir"
                        )
                    ));
                    ui.collapsing(tr("View summary", "Özeti görüntüle"), |ui| {
                        ui.label(&s.text);
                    });
                }
            });
        });
}
