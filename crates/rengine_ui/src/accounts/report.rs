//! Read-only usage observations. A rate limit is independent of a spending cap.
use super::*;
use rengine_ai::provider::profiles::{Report, Window};

fn quantity(n: f64) -> String {
    format!("{n:.6}")
        .trim_end_matches('0')
        .trim_end_matches('.')
        .into()
}

// The full local timestamp (including offset and seconds) stays in the tooltip.
pub(super) fn stamp(at: i64) -> String {
    let full = local(at);
    let Some((date, rest)) = full.split_once(' ') else {
        return full;
    };
    let time = rest.get(..5).unwrap_or(rest);
    if local(now())
        .split_once(' ')
        .is_some_and(|(today, _)| today == date)
    {
        return format!("{} {time}", tr("Today", "Bugün"));
    }
    let mut parts = date.split('-');
    if let (Some(year), Some(month), Some(day)) = (parts.next(), parts.next(), parts.next()) {
        return tr(
            &format!("{date}  {time}"),
            &format!("{day}.{month}.{year}  {time}"),
        )
        .into();
    }
    full
}

fn countdown(seconds: i64) -> String {
    let d = seconds / 86400;
    let h = seconds / 3600 % 24;
    let m = seconds / 60 % 60;
    if seconds <= 0 {
        tr("Refresh to verify", "Yenileyerek doğrulayın").into()
    } else if d > 0 {
        format!("{d}{} {h}{}", tr("d", " gün"), tr("h", " sa"))
    } else if h > 0 {
        format!("{h}{} {m}{}", tr("h", " sa"), tr("m", " dk"))
    } else if m > 0 {
        format!("{m}{}", tr("m", " dk"))
    } else {
        format!("{seconds}{}", tr("s", " sn"))
    }
}

pub(super) fn reset(ui: &mut Ui, title: &str, at: i64) {
    let left = at.saturating_sub(now());
    let text = if ui.available_width() < 315. {
        format!(
            "{title}  {}  ·  {}",
            stamp(at),
            if left > 0 {
                countdown(left)
            } else {
                tr("Check", "Kontrol et").into()
            }
        )
    } else {
        format!("{title}    {}  ·  {}", stamp(at), countdown(left))
    };
    ui.add(egui::Label::new(RichText::new(text).size(14.).color(theme().mid)).wrap())
        .on_hover_text(local(at));
    if left > 0 && ui.is_rect_visible(ui.min_rect()) {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_secs(if left <= 60 {
                1
            } else {
                30
            }));
    }
}

fn window_title(label: &str) -> String {
    if let Some(period) = label
        .strip_prefix("Codex · ")
        .and_then(|s| s.strip_suffix(" (%)"))
    {
        for (unit, title) in [
            ('h', tr("-hour limit", " saatlik kota")),
            ('d', tr("-day limit", " günlük kota")),
            ('m', tr("-minute limit", " dakikalık kota")),
        ] {
            if let Some(n) = period.strip_suffix(unit)
                && n.parse::<u64>().is_ok()
            {
                return format!("{n}{title}");
            }
        }
    }
    if let Some(name) = label.strip_prefix("Rate · ") {
        let unit = match name {
            "requests" => "İstek",
            "tokens" => "Token",
            "input-tokens" => "Girdi tokenı",
            "output-tokens" => "Çıktı tokenı",
            "project-tokens" => "Proje tokenı",
            "project-requests" => "Proje isteği",
            _ => name,
        };
        return tr(label, &format!("{unit} hız sınırı")).into();
    }
    if label.ends_with(" USD") {
        let translated = label
            .replace("Budget", "Bütçe")
            .replace("Key", "Anahtar")
            .replace("Account", "Hesap")
            .replace("daily", "günlük")
            .replace("weekly", "haftalık")
            .replace("monthly", "aylık")
            .replace("total", "toplam");
        return tr(label, &translated).into();
    }
    label.to_owned()
}

fn amount(label: &str, n: f64, percent: bool) -> String {
    let value = quantity(n);
    if percent {
        format!("{label} {}", tr(&format!("{value}%"), &format!("%{value}")))
    } else {
        format!("{label} {value}")
    }
}

fn window(ui: &mut Ui, w: &Window) {
    ui.spacing_mut().item_spacing = vec2(10., 6.);
    let percent = w.label.ends_with("(%)");
    let title = window_title(&w.label);
    let used = w.used.map(|n| amount(tr("Used", "Kullanılan"), n, percent));
    let left = w.remaining.map(|n| amount(tr("Left", "Kalan"), n, percent));
    let color = if w.remaining == Some(0.) { RED } else { CYAN };
    ui.horizontal_wrapped(|ui| {
        let title = ui.label(heading(ui, &title, 16.));
        let mut used = used.map(|s| RichText::new(s).size(14.).color(theme().mid));
        let left = left.map(|s| heading(ui, &s, 17.).color(color));
        let mut tooltip = w.label.clone();
        if let Some(left) = &left {
            let width = |value: &RichText| {
                egui::WidgetText::from(value.clone())
                    .into_galley(
                        ui,
                        Some(egui::TextWrapMode::Extend),
                        f32::INFINITY,
                        egui::TextStyle::Body,
                    )
                    .size()
                    .x
            };
            let space = ui.available_size_before_wrap().x - width(left) - 2.;
            let used_width = used
                .as_ref()
                .map_or(0., |text| width(text) + ui.spacing().item_spacing.x);
            // For percentage windows the used amount is redundant on small screens.
            let gap = if percent
                && used_width > space
                && let Some(text) = used.take()
            {
                tooltip.push('\n');
                tooltip.push_str(text.text());
                space
            } else {
                space - used_width
            };
            if gap > 0. {
                ui.add_space(gap);
            }
        }
        title.on_hover_text(tooltip);
        for text in [used, left].into_iter().flatten() {
            ui.add(egui::Label::new(text).extend());
        }
    });
    if let Some((used, left)) = w.used.zip(w.remaining)
        && used + left > 0.
    {
        let rect = row(ui, 7.);
        let p = ui.painter();
        p.rect_filled(rect, 4, theme().border);
        let fraction = (left / (used + left)).clamp(0., 1.) as f32;
        if fraction > 0. {
            p.rect_filled(
                egui::Rect::from_min_size(rect.min, vec2(rect.width() * fraction, rect.height())),
                4,
                CYAN,
            );
        }
    }
    if let Some(at) = w.reset {
        reset(ui, tr("Reset", "Yenilenme"), at);
    }
}

pub(super) fn show(ui: &mut Ui, report: &Report) {
    if !report
        .windows
        .iter()
        .any(|w| w.budget && w.remaining.is_some())
    {
        ui.weak(tr(
            "Remaining quota    Provider does not report",
            "Kalan kota    Sağlayıcı bildirmiyor",
        ));
    }
    let paired = ui.available_width() >= 680.;
    for group in report.windows.chunks(if paired { 2 } else { 1 }) {
        if let [first, second] = group {
            ui.scope(|ui| {
                ui.spacing_mut().item_spacing.x = 36.;
                let center = ui.available_rect_before_wrap().center().x;
                let top = ui.cursor().top();
                ui.columns(2, |cols| {
                    window(&mut cols[0], first);
                    window(&mut cols[1], second);
                });
                ui.painter()
                    .vline(center, top..=ui.min_rect().bottom(), (1., theme().border));
            });
        } else {
            window(ui, &group[0]);
        }
    }
    if report.windows.iter().any(|w| !w.budget) || report.tokens.is_some() {
        ui.weak(tr(
            "Rate limits and request tokens are separate from spend limits and context.",
            "Hız sınırları ve istek tokenları, harcama kotasından ve bağlamdan ayrıdır.",
        ));
    }
    if report.windows.iter().all(|w| w.reset.is_none()) {
        ui.weak(tr(
            "Reset    Provider does not report",
            "Yenilenme    Sağlayıcı bildirmiyor",
        ));
    }
    if let Some(t) = report.retry_after {
        reset(ui, tr("Retry after", "Yeniden deneme"), t);
    }
    if let Some(tokens) = report.tokens {
        ui.weak(format!(
            "{}   {tokens}",
            tr("Last request · tokens", "Son istek · token")
        ));
    }
}
