//! The Graphics page of the settings.
//!
//! Every choice applies at once instead of waiting for "Save settings". Only the person can
//! judge a picture, and the measured numbers below the card show at once what it costs.

use egui::{
    Align, Align2, CollapsingHeader, Color32, FontId, Frame, Label, Layout, Margin, Rect, RichText,
    Sense, Slider, StrokeKind, Ui, UiBuilder, WidgetInfo, WidgetType, pos2, vec2,
};

use super::*;
use crate::{
    assistant::{heading, primary},
    controls::*,
    preferences::{choice, section, toggle},
};

/// Below this width a control moves under its title.
const ROOMY: f32 = 440.;
/// Width of a control beside its title.
const CONTROL: f32 = 340.;
/// PCI number of NVIDIA.
const NVIDIA: u32 = 0x10de;

impl Level {
    fn label(self) -> &'static str {
        match self {
            Self::Low => tr("Low", "Düşük"),
            Self::Medium => tr("Medium", "Orta"),
            Self::High => tr("High", "Yüksek"),
            Self::Ultra => tr("Ultra", "En yüksek"),
        }
    }

    fn purpose(self) -> &'static str {
        match self {
            Self::Low => tr("Fastest, softer picture", "En hızlı, daha yumuşak görüntü"),
            Self::Medium => tr("For built-in graphics", "Tümleşik kartlar için"),
            Self::High => tr("Sharp, every pixel", "Net, her piksel çizilir"),
            Self::Ultra => tr("Finest edges and shadows", "En ince kenar ve gölge"),
        }
    }
}

impl Shadows {
    const ALL: [Self; 4] = [Self::Off, Self::Low, Self::Medium, Self::High];

    fn label(self) -> &'static str {
        match self {
            Self::Off => tr("Off", "Kapalı"),
            Self::Low => tr("Low", "Düşük"),
            Self::Medium => tr("Medium", "Orta"),
            Self::High => tr("High", "Yüksek"),
        }
    }

    /// Mebibytes of its texture with four bytes per texel.
    fn memory(self) -> u32 {
        match self {
            Self::Off => 0,
            Self::Low => 4,
            Self::Medium => 16,
            Self::High => 64,
        }
    }
}

impl Kind {
    fn label(self) -> &'static str {
        match self {
            Self::Discrete => tr("Separate card", "Ayrı ekran kartı"),
            Self::Integrated => tr("Built into the processor", "İşlemciye tümleşik"),
            Self::Other => tr("Type unknown", "Türü bilinmiyor"),
            Self::Software => tr("The processor draws, slow", "İşlemci çizer, yavaştır"),
        }
    }
}

/// Fill the named gaps of a translated sentence.
fn fill<const N: usize>(text: &str, values: [(&str, &str); N]) -> String {
    values.iter().fold(text.to_owned(), |text, (gap, value)| {
        text.replace(gap, value)
    })
}

/// Small text below a control.
fn note(text: impl Into<String>) -> RichText {
    RichText::new(text).size(12.).color(theme().mid)
}

fn percent(value: u32) -> String {
    format!("{}{value}{}", tr("", "%"), tr("%", ""))
}

fn milliseconds(value: f32, places: usize) -> String {
    format!("{} ms", decimal(f64::from(value), places))
}

pub(super) fn bytes(value: u64) -> String {
    let mega = value as f64 / f64::from(1 << 20);
    if mega < 1000. {
        return format!("{mega:.0} MB");
    }
    let giga = mega / 1024.;
    format!("{} GB", decimal(giga, usize::from(giga < 9.95)))
}

fn pixels([width, height]: [u32; 2]) -> String {
    format!("{width} × {height}")
}

impl State {
    /// Everything between the title and the footer of the settings.
    pub(crate) fn page(&mut self, ui: &mut Ui, view: &View) {
        let mut next = view.settings.clone();
        // A search loads every driver, so it waits until somebody looks at this page.
        if view.cards.is_none() {
            self.command.get_or_insert(Command::Search);
        }
        self.status(ui, view);
        ui.add_space(6.);
        let samples = view
            .active
            .as_ref()
            .map_or(&SAMPLES[..], |active| &active.support.samples);
        levels(ui, view, samples, &mut next.quality);
        ui.add_space(6.);
        self.details(ui, view, samples, &mut next.quality);
        ui.separator();
        pace(ui, view, &mut next);
        ui.separator();
        self.cards(ui, view, &mut next);
        absent(ui, view);
        ui.add_space(8.);
        if next != view.settings {
            self.command = Some(Command::Apply(next));
        }
    }

    /// Ask whether the new device draws a correct picture.
    pub(crate) fn trial(&mut self, ui: &mut Ui, view: &View) {
        let Some(seconds) = view.trial else { return };
        Frame::new()
            .fill(PURPLE_FILL)
            .stroke((1., VIOLET))
            .corner_radius(9)
            .inner_margin(Margin::same(12))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.strong(tr(
                    "Does the picture look right?",
                    "Görüntü düzgün görünüyor mu?",
                ));
                ui.label(
                    RichText::new(fill(
                        tr(
                            "Otherwise the previous card and interface return in {n} s.",
                            "Onay gelmezse önceki kart ve arabirim {n} saniye içinde geri gelir.",
                        ),
                        [("{n}", &seconds.to_string())],
                    ))
                    .color(TEXT),
                );
                ui.horizontal_wrapped(|ui| {
                    if primary(ui, tr("Keep it", "Böyle kalsın"), true) {
                        self.command = Some(Command::Keep);
                    }
                    if ui.button(tr("Go back now", "Hemen geri dön")).clicked() {
                        self.command = Some(Command::Back);
                    }
                });
            });
    }

    /// The card in use, what it achieves and what went wrong with it.
    fn status(&mut self, ui: &mut Ui, view: &View) {
        Frame::new()
            .fill(theme().header)
            .stroke((1., theme().border))
            .corner_radius(9)
            .inner_margin(Margin::same(14))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let symbol = ui.cursor().min + vec2(14., 19.);
                icon(ui.painter(), symbol, 24., Icon::Screen, CYAN);
                let mut text = ui.available_rect_before_wrap();
                text.min.x += 40.;
                ui.scope_builder(UiBuilder::new().max_rect(text), |ui| {
                    ui.spacing_mut().item_spacing.y = 2.;
                    let Some(active) = &view.active else {
                        ui.label(tr(
                            "No graphics card in use yet",
                            "Henüz bir ekran kartı kullanılmıyor",
                        ));
                        return;
                    };
                    let name = RichText::new(&active.card.name).size(15.).strong();
                    ui.add(Label::new(name).wrap());
                    let mut facts = vec![
                        active.support.api.label().to_owned(),
                        active.kind.label().to_owned(),
                    ];
                    if !active.support.driver.is_empty() {
                        facts.push(format!(
                            "{} {}",
                            tr("Driver", "Sürücü"),
                            active.support.driver
                        ));
                    }
                    // In the same place, because a line of its own would move the whole page while
                    // somebody points at its entries.
                    let facts = if view.busy {
                        let text = tr("Starting the graphics card…", "Ekran kartı başlatılıyor…");
                        note(text).color(CYAN)
                    } else {
                        note(facts.join("  ·  "))
                    };
                    ui.add(Label::new(facts).wrap());
                });
                ui.add_space(4.);
                metrics(ui, view);
                if let Some(numbers) = view.numbers.as_ref().filter(|n| n.recent.len() > 1) {
                    ui.add_space(4.);
                    graph(ui, &numbers.recent, goal(view));
                }
            });
        let because = |ui: &mut Ui, reason: &str| {
            ui.label(note(format!("{} {reason}", tr("Reason:", "Neden:"))));
        };
        let mismatch = mismatch(view);
        if let Some(notice) = &view.notice {
            let color = if notice.failed { RED } else { CYAN };
            ui.colored_label(color, crate::locale::feedback(&notice.text));
            if let (None, Some(reason)) = (&mismatch, &view.reason) {
                because(ui, &crate::locale::feedback(reason));
            }
        }
        if let Some(text) = mismatch {
            ui.colored_label(RED, text);
            // Nothing was tried with an interface that did not finish its last start.
            let skipped = (view.settings.api).is_some_and(|api| view.skipped.contains(&api));
            let unfinished = tr(
                "the last start with it did not finish",
                "onunla yapılan son açılış tamamlanmadı",
            );
            let reason = view.reason.as_deref().map(crate::locale::feedback);
            if let Some(reason) = reason.or_else(|| skipped.then(|| unfinished.into())) {
                because(ui, &reason);
            }
            if follow(ui.button(tr("Try again", "Yeniden dene"))).clicked() {
                self.command = Some(Command::Apply(view.settings.clone()));
            }
        }
    }

    fn details(&mut self, ui: &mut Ui, view: &View, samples: &[u32], quality: &mut Quality) {
        section(ui, tr("Details", "Ayrıntılar"));
        let work = view.numbers.as_ref().and_then(|numbers| numbers.work);
        let scale = self.scale.unwrap_or(quality.scale);
        let cost = format!(
            "{} {}",
            resolution(view, scale, self.scale.is_some()),
            if scale < *SCALE.end() {
                tr(
                    "Nothing changes the speed more.",
                    "Hızı en çok bu ayar değiştirir.",
                )
            } else {
                tr(
                    "Fewer are faster, the picture is enlarged afterwards.",
                    "Daha azı hızlandırır, görüntü sonradan büyütülür.",
                )
            }
        );
        let title = tr("Resolution", "Çözünürlük");
        option(ui, "scale", title, &cost, work.map(|w| w.scene), |ui| {
            slide(ui, title, &mut self.scale, &mut quality.scale, SCALE);
        });
        if scale < *SCALE.end() {
            let title = tr("Enlarging", "Büyütme");
            let cost = match quality.upscaler {
                Upscaler::Fsr1 => tr(
                    "AMD FSR 1 keeps edges sharp on every card, but takes longer.",
                    "AMD FSR 1 kenarları her kartta net tutar ama daha uzun sürer.",
                ),
                Upscaler::Bilinear => tr(
                    "The cheapest way, but the picture becomes blurry.",
                    "En hafif yöntemdir ama görüntü bulanıklaşır.",
                ),
            };
            let items = [
                (Upscaler::Fsr1, "FSR 1", true),
                (Upscaler::Bilinear, tr("Simple", "Basit"), true),
            ];
            option(ui, "upscaler", title, cost, work.map(|w| w.finish), |ui| {
                segments(ui, title, &items, &mut quality.upscaler);
            });
            if quality.upscaler == Upscaler::Fsr1 {
                let title = tr("Sharpness", "Keskinlik");
                let cost = tr(
                    "Makes the enlarged picture crisper at the same speed.",
                    "Büyütülen görüntüyü keskinleştirir, hızı değiştirmez.",
                );
                option(ui, "sharpness", title, cost, None, |ui| {
                    slide(
                        ui,
                        title,
                        &mut self.sharpness,
                        &mut quality.sharpness,
                        0..=100,
                    );
                });
            }
        }
        edges(ui, view, samples, quality);
        let title = tr("Shadows", "Gölgeler");
        let items = Shadows::ALL.map(|shadows| (shadows, shadows.label(), true));
        let cost = if quality.shadows == Shadows::Off {
            tr(
                "The sun casts no shadows, which costs nothing.",
                "Güneş gölge düşürmez, yükü de olmaz.",
            )
            .into()
        } else {
            fill(
                tr(
                    "Sharper shadows need more memory, {n} MB now. They are drawn again only when something moves.",
                    "Daha net gölge daha çok bellek ister, şu an {n} MB. Yalnızca bir şey hareket edince yeniden çizilir.",
                ),
                [("{n}", &quality.shadows.memory().to_string())],
            )
        };
        option(ui, "shadows", title, &cost, work.map(|w| w.shadows), |ui| {
            segments(ui, title, &items, &mut quality.shadows);
        });
    }

    fn cards(&mut self, ui: &mut Ui, view: &View, next: &mut Settings) {
        ui.horizontal(|ui| {
            section(ui, tr("Graphics card", "Ekran kartı"));
            if view.cards.is_some() {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if follow(ui.button(tr("Search again", "Yeniden ara"))).clicked() {
                        self.command = Some(Command::Search);
                    }
                });
            }
        });
        let locked = if view.busy {
            Some(tr(
                "Wait until the new card has started.",
                "Yeni kart başlayana kadar bekleyin.",
            ))
        } else if view.trial.is_some() {
            Some(tr(
                "First answer whether the picture looks right.",
                "Önce görüntünün düzgün olup olmadığını onaylayın.",
            ))
        } else {
            None
        };
        let Some(cards) = &view.cards else {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(tr(
                    "Looking for graphics cards…",
                    "Ekran kartları aranıyor…",
                ));
            });
            return;
        };
        ui.add_enabled_ui(locked.is_none(), |ui| {
            choose_card(ui, view, cards, next);
            choose_api(ui, view, cards, next);
        });
        // Below the list, because a new line above it would move the entries under the pointer.
        if let Some(reason) = locked {
            ui.label(note(reason));
        }
    }
}

/// Four numbers with the text that explains each of them.
fn metrics(ui: &mut Ui, view: &View) {
    let numbers = view.numbers.as_ref().filter(|numbers| numbers.frames > 0);
    let waiting = || tr("Measuring…", "Ölçülüyor…").to_owned();
    let silent = || tr("This driver cannot tell", "Bu sürücü bildirmiyor").to_owned();
    let rate = match (view.settings.limit, view.screen) {
        (limit, Some(hertz))
            if view.settings.vsync && limit.is_none_or(|n| u32::from(n) >= hertz) =>
        {
            format!("{} {hertz} Hz", tr("Screen", "Ekran"))
        }
        (Some(limit), _) => format!("{} {limit}", tr("Limit", "Sınır")),
        (None, _) => tr("No limit", "Sınır yok").into(),
    };
    let work = numbers.and_then(|numbers| numbers.work);
    let timing = view.active.as_ref().is_none_or(|a| a.support.timing);
    let processor = numbers.and_then(|numbers| numbers.processor);
    let memory = view.memory.unwrap_or_default();
    let cells = [
        ("FPS", numbers.map(|n| format!("{:.0}", n.fps)), rate),
        (
            tr("Frame time", "Kare süresi"),
            numbers.map(|n| milliseconds(n.frame, 1)),
            numbers.map_or_else(waiting, |n| {
                format!(
                    "{} {}",
                    tr("Slowest 1%", "En yavaş %1"),
                    milliseconds(n.slow, 1)
                )
            }),
        ),
        (
            tr("Scene (GPU)", "Sahne (GPU)"),
            work.map(|work| milliseconds(work.total(), 2)),
            match (work, processor) {
                (None, _) if !timing => silent(),
                (_, Some(time)) => format!("{} {}", tr("CPU", "İşlemci"), milliseconds(time, 2)),
                _ => waiting(),
            },
        ),
        (
            "VRAM",
            memory.used.map(bytes),
            match (memory.all, memory.total) {
                (Some(all), Some(total)) => format!(
                    "{} {} / {}",
                    tr("All programs", "Tüm programlar"),
                    bytes(all),
                    bytes(total)
                ),
                (Some(all), None) => {
                    format!("{} {}", tr("All programs", "Tüm programlar"), bytes(all))
                }
                (None, Some(total)) => {
                    format!("{} {}", tr("Card has", "Kartta"), bytes(total))
                }
                (None, None) if memory.used.is_some() => {
                    tr("Used by REngine", "REngine kullanıyor").into()
                }
                (None, None) => silent(),
            },
        ),
    ];
    let columns = if ui.available_width() < ROOMY { 2 } else { 4 };
    for cells in cells.chunks(columns) {
        ui.columns(columns, |columns| {
            for (ui, (title, value, detail)) in columns.iter_mut().zip(cells) {
                ui.spacing_mut().item_spacing.y = 2.;
                ui.label(note(*title));
                let value = value.as_deref().unwrap_or("—");
                ui.label(heading(ui, value, 20.));
                ui.label(note(detail.as_str()));
            }
        });
    }
}

/// Longest time of a frame that keeps up with the limit or the screen.
fn goal(view: &View) -> Option<f32> {
    let limit = view.settings.limit.map(u32::from);
    let screen = view.screen.filter(|_| view.settings.vsync);
    let rate = limit.into_iter().chain(screen).min()?;
    (rate > 0).then_some(1000. / rate as f32)
}

/// Times of the last frames as a line. Peaks are the frames that a person feels.
fn graph(ui: &mut Ui, recent: &[f32], goal: Option<f32>) {
    let head = row(ui, 16.);
    let p = ui.painter().clone();
    let title = fill(
        tr("Last {n} frames", "Son {n} kare"),
        [("{n}", &recent.len().to_string())],
    );
    label(&p, head.left_center(), &title, 12., theme().mid);
    if let Some(goal) = goal {
        let text = p.text(
            head.right_center(),
            Align2::RIGHT_CENTER,
            format!("{} {}", tr("Goal", "Hedef"), milliseconds(goal, 1)),
            FontId::proportional(12.),
            theme().mid,
        );
        let sample = text.left() - 24. ..=text.left() - 7.;
        p.hline(sample, head.center().y, (1.5, theme().field));
    }
    let r = row(ui, 40.);
    p.rect_filled(r, 4, theme().inset);
    let highest = recent
        .iter()
        .copied()
        .filter(|time| time.is_finite())
        .chain(goal.map(|goal| goal * 1.6))
        .fold(1_f32, f32::max);
    let height = |time: f32| {
        let share = if time.is_finite() { time / highest } else { 1. };
        r.bottom() - 3. - (r.height() - 6.) * share.clamp(0., 1.)
    };
    if let Some(goal) = goal {
        p.hline(r.x_range(), height(goal), (1.5, theme().field));
    }
    let step = r.width() / (recent.len() - 1).max(1) as f32;
    let points = recent
        .iter()
        .enumerate()
        .map(|(i, &time)| pos2(r.left() + step * i as f32, height(time)))
        .collect();
    p.line(points, (1.5, CYAN));
}

/// What draws although something else was wanted.
fn mismatch(view: &View) -> Option<String> {
    let active = view.active.as_ref().filter(|_| !view.busy)?;
    let settings = &view.settings;
    if let Some(card) = settings.card.as_ref().filter(|c| !c.matches(&active.card)) {
        let missing = view
            .cards
            .as_ref()
            .is_some_and(|cards| !cards.iter().any(|c| c.id.matches(card)));
        let text = if missing {
            tr(
                "{a} is not in this computer. {b} draws instead.",
                "{a} bu bilgisayarda yok. Şu an {b} çiziyor.",
            )
        } else {
            tr(
                "{a} could not be started. {b} draws instead.",
                "{a} başlatılamadı. Şu an {b} çiziyor.",
            )
        };
        return Some(fill(
            text,
            [("{a}", &card.name), ("{b}", &active.card.name)],
        ));
    }
    let api = settings.api.filter(|api| *api != active.support.api)?;
    Some(fill(
        tr(
            "{a} could not be started. {b} is used instead.",
            "{a} başlatılamadı. Şu an {b} kullanılıyor.",
        ),
        [("{a}", api.label()), ("{b}", active.support.api.label())],
    ))
}

/// The named bundles, and the word "Custom" as soon as a single option leaves them.
fn levels(ui: &mut Ui, view: &View, samples: &[u32], quality: &mut Quality) {
    let current = Level::of(*quality, samples);
    ui.horizontal(|ui| {
        section(ui, tr("Quality", "Kalite"));
        if current.is_none() {
            ui.label(RichText::new(tr("Custom", "Özel")).color(CYAN));
        }
    });
    let columns = if ui.available_width() < ROOMY { 2 } else { 4 };
    let gap = 10.;
    for levels in Level::ALL.chunks(columns) {
        let all = row(ui, 76.);
        let width = (all.width() - gap * (columns - 1) as f32) / columns as f32;
        for (i, &level) in levels.iter().enumerate() {
            let left = all.left() + (width + gap) * i as f32;
            let tile = Rect::from_min_size(pos2(left, all.top()), vec2(width, all.height()));
            let selected = current == Some(level);
            let hit = choice(ui, tile, ("level", level as u8), level.label(), selected);
            let (fill, edge) = match (selected, hit.hovered()) {
                (true, _) => (ACTIVE, CYAN),
                (false, true) => (HOVER, theme().mid),
                (false, false) => (theme().header, theme().field),
            };
            let p = ui.painter();
            p.rect(tile, 8, fill, (1., edge), StrokeKind::Inside);
            dot(p, tile.left_top() + vec2(17., 19.), selected, edge);
            let color = if selected { CYAN } else { theme().text };
            let at = tile.left_top() + vec2(31., 19.);
            label(p, at, level.label(), 14., color);
            let purpose = p.layout(
                level.purpose().into(),
                FontId::proportional(12.),
                if selected { TEXT } else { theme().mid },
                width - 20.,
            );
            p.galley(tile.left_top() + vec2(11., 35.), purpose, TEXT);
            if hit.clicked() {
                *quality = level.quality();
            }
        }
    }
    ui.label(note(format!(
        "{} {}",
        tr(
            "Suggested for this computer:",
            "Bu bilgisayar için önerilen:"
        ),
        view.suggested.label()
    )));
}

fn dot(p: &egui::Painter, at: egui::Pos2, selected: bool, edge: Color32) {
    p.circle_stroke(at, 6.5, (1.5, edge));
    if selected {
        p.circle_filled(at, 3.5, CYAN);
    }
}

/// How many pixels are drawn, or would be drawn at the value under the pointer.
fn resolution(view: &View, scale: u8, held: bool) -> String {
    let numbers = view.numbers.as_ref();
    let Some(numbers) = numbers.filter(|n| !n.inner.contains(&0) && !n.outer.contains(&0)) else {
        let share = percent((u32::from(scale) * u32::from(scale)).div_ceil(100));
        return fill(
            tr("Draws {n} of the pixels.", "Çizilen piksel oranı {n}."),
            [("{n}", &share)],
        );
    };
    let outer = numbers.outer;
    let inner = if held {
        outer.map(|side| side.saturating_mul(scale.into()).div_ceil(100))
    } else {
        numbers.inner
    };
    if inner == outer {
        return fill(
            tr("Draws all {a} pixels.", "{a} pikselin tamamı çizilir."),
            [("{a}", &pixels(outer))],
        );
    }
    let area = |[width, height]: [u32; 2]| f64::from(width) * f64::from(height);
    let share = (100. * area(inner) / area(outer)).round() as u32;
    fill(
        tr(
            "Draws {a} instead of {b} pixels ({n}).",
            "{b} yerine {a} piksel çizilir ({n}).",
        ),
        [
            ("{a}", &pixels(inner)),
            ("{b}", &pixels(outer)),
            ("{n}", &percent(share)),
        ],
    )
}

fn edges(ui: &mut Ui, view: &View, samples: &[u32], quality: &mut Quality) {
    let title = tr("Smooth edges", "Kenar yumuşatma");
    let items = SAMPLES.map(|count| {
        let text = match count {
            1 => tr("Off", "Kapalı"),
            2 => "2×",
            4 => "4×",
            _ => "8×",
        };
        (count, text, samples.contains(&count))
    });
    let mut cost = tr(
        "More samples smooth the edges, but take more memory and time.",
        "Daha çok örnek kenarları yumuşatır ama daha fazla bellek ve süre ister.",
    )
    .to_owned();
    let without: Vec<_> = items.iter().filter(|i| !i.2).map(|i| i.1).collect();
    if let Some(active) = view.active.as_ref().filter(|_| !without.is_empty()) {
        cost.push(' ');
        cost.push_str(&fill(
            tr("{b} cannot do {a} with {c}.", "{b}, {c} ile {a} sunmuyor."),
            [
                ("{a}", &without.join(", ")),
                ("{b}", &active.card.name),
                ("{c}", active.support.api.label()),
            ],
        ));
    }
    let mut shown = quality.fit(samples).samples;
    let before = shown;
    option(ui, "samples", title, &cost, None, |ui| {
        segments(ui, title, &items, &mut shown);
    });
    if shown != before {
        quality.samples = shown;
    }
}

/// Frame limit, vertical sync and the numbers in the viewport.
fn pace(ui: &mut Ui, view: &View, next: &mut Settings) {
    section(ui, tr("Speed", "Hız"));
    let title = tr("Frame limit (FPS)", "Kare sınırı (FPS)");
    let mut rates: Vec<u16> = LIMITS.into_iter().chain(next.limit).collect();
    if let Some(rate) = view.screen.and_then(|rate| u16::try_from(rate).ok())
        && rate >= LIMITS[0]
        && !rates.iter().any(|known| known.abs_diff(rate) < 2)
    {
        rates.push(rate);
    }
    rates.sort_unstable();
    rates.dedup();
    let texts: Vec<_> = rates.iter().map(u16::to_string).collect();
    let mut items: Vec<_> = rates
        .iter()
        .zip(&texts)
        .map(|(rate, text)| (Some(*rate), text.as_str(), true))
        .collect();
    items.push((None, tr("Off", "Yok"), true));
    let cost = match (next.limit, view.screen) {
        (limit, Some(hertz)) if next.vsync && limit.is_none_or(|n| u32::from(n) > hertz) => fill(
            tr(
                "Vertical sync already stops at the {n} Hz of the screen.",
                "Dikey eşitleme zaten ekranın {n} Hz hızında durur.",
            ),
            [("{n}", &hertz.to_string())],
        ),
        (None, _) if !next.vsync => tr(
            "Without a limit the card works at full load all the time.",
            "Sınır olmayınca kart sürekli tam yükte çalışır.",
        )
        .into(),
        _ => tr(
            "A limit saves power and keeps the fan quiet.",
            "Sınır, elektrik tüketimini ve fan sesini azaltır.",
        )
        .into(),
    };
    option(ui, "limit", title, &cost, None, |ui| {
        segments(ui, title, &items, &mut next.limit);
    });
    toggle(ui, &mut next.vsync, tr("Vertical sync", "Dikey eşitleme"));
    ui.label(note(tr(
        "Waits for the screen, so that no picture appears torn.",
        "Ekranı bekler, böylece görüntü yırtılmaz.",
    )));
    toggle(
        ui,
        &mut next.overlay,
        tr("Numbers in the 3D view", "Ölçümleri 3B görünümde göster"),
    );
    ui.label(note(tr(
        "FPS, frame time, GPU time of the scene and VRAM in the corner, also during Play.",
        "FPS, kare süresi, sahnenin GPU süresi ve VRAM köşede durur, oyun testinde de görünür.",
    )));
}

fn choose_card(ui: &mut Ui, view: &View, cards: &[Card], next: &mut Settings) {
    if cards.is_empty() {
        ui.label(tr(
            "No graphics card with a working driver was found. Install the driver of its manufacturer and search again.",
            "Çalışan sürücüsü olan bir ekran kartı bulunamadı. Üreticinin sürücüsünü kurup yeniden arayın.",
        ));
        return;
    }
    let mut picked = next.card.clone();
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 4.;
        let fastest = tr(
            "The fastest card of this computer",
            "Bu bilgisayarın en hızlı kartı",
        );
        let automatic = tr("Automatic", "Otomatik");
        if radio(ui, "automatic", automatic, fastest, next.card.is_none()) {
            picked = None;
        }
        for (i, card) in cards.iter().enumerate() {
            let used = view
                .active
                .as_ref()
                .is_some_and(|active| active.card.matches(&card.id));
            let mut detail = card.kind.label().to_owned();
            if used {
                detail = format!("{detail}  ·  {}", tr("in use", "kullanılıyor"));
            }
            let selected = next.card.as_ref().is_some_and(|c| c.matches(&card.id));
            if radio(ui, ("card", i), &card.id.name, &detail, selected) {
                picked = Some(card.id.clone());
            }
        }
    });
    if picked != next.card {
        // Do not start a new card with an interface that it does not have or that failed.
        let offers = |api| {
            let mut apis = cards
                .iter()
                .filter(|card| picked.as_ref().is_none_or(|id| id.matches(&card.id)))
                .flat_map(|card| &card.apis);
            apis.any(|support| support.api == api) && !view.skipped.contains(&api)
        };
        next.api = next.api.filter(|api| offers(*api));
        next.card = picked;
    }
}

fn choose_api(ui: &mut Ui, view: &View, cards: &[Card], next: &mut Settings) {
    let mut all: Vec<Api> = cards
        .iter()
        .flat_map(|card| card.apis.iter().map(|support| support.api))
        .chain(view.skipped.iter().copied())
        .collect();
    all.sort_unstable();
    all.dedup();
    if all.len() < 2 {
        return;
    }
    ui.add_space(4.);
    let chosen = next
        .card
        .as_ref()
        .and_then(|id| cards.iter().find(|card| card.id.matches(id)));
    // The driver of a skipped interface was not asked, so nothing speaks against trying it.
    let offered = |api| {
        view.skipped.contains(&api)
            || chosen.is_none_or(|card| card.apis.iter().any(|s| s.api == api))
    };
    let mut items = vec![(None, tr("Automatic", "Otomatik"), true)];
    items.extend(
        all.iter()
            .map(|&api| (Some(api), api.label(), offered(api))),
    );
    let mut cost = tr(
        "The picture is the same. Only drawing starts again, the project stays open.",
        "Görüntü aynıdır. Yalnızca çizim yeniden başlar, proje açık kalır.",
    )
    .to_owned();
    if let Some(card) = chosen {
        for &api in all.iter().filter(|api| !offered(**api)) {
            cost.push(' ');
            cost.push_str(&fill(
                tr("{a} does not offer {b}.", "{a}, {b} sunmuyor."),
                [("{a}", &card.id.name), ("{b}", api.label())],
            ));
        }
    }
    let title = tr("Interface", "Grafik arabirimi");
    option(ui, "interface", title, &cost, None, |ui| {
        segments(ui, title, &items, &mut next.api);
    });
    // The message below the card already covers the one that is chosen.
    for api in view.skipped.iter().filter(|api| next.api != Some(**api)) {
        ui.colored_label(
            RED,
            fill(
                tr(
                    "{a} is skipped, because the last start with it did not finish. Choose it to try again.",
                    "{a} atlanıyor, çünkü onunla son açılış tamamlanmadı. Yeniden denemek için seçin.",
                ),
                [("{a}", api.label())],
            ),
        );
    }
}

/// Known techniques that REngine does not have, instead of switches without effect.
fn absent(ui: &mut Ui, view: &View) {
    let active = view.active.as_ref();
    let nvidia = active.is_some_and(|a| a.card.vendor == NVIDIA && a.card.name.contains("RTX"));
    // The card can do it even if the interface in use does not offer it.
    let cards = view.cards.iter().flatten();
    let same = cards.filter(|card| active.is_some_and(|a| a.card.matches(&card.id)));
    let mut offers = same.flat_map(|card| &card.apis);
    let rays = active.is_some_and(|a| a.support.rays) || offers.any(|support| support.rays);
    let rows = [
        (
            "NVIDIA DLSS",
            if nvidia {
                tr(
                    "This card could use it. NVIDIA’s closed SDK has its own license, which only you can accept, and it needs motion data that REngine does not draw yet.",
                    "Bu kart kullanabilir. NVIDIA’nın kapalı SDK’sı ayrı bir lisans ister, onu yalnızca siz kabul edebilirsiniz. Ayrıca REngine’in henüz çizmediği hareket verisi gerekir.",
                )
            } else {
                tr("Needs an NVIDIA RTX card.", "NVIDIA RTX kartı gerekir.")
            },
        ),
        (
            tr("Ray tracing (RTX)", "Işın izleme (RTX)"),
            if rays {
                tr(
                    "This card could do it, but REngine draws light and shadows without rays.",
                    "Bu kart yapabilir ama REngine ışığı ve gölgeyi ışın kullanmadan çizer.",
                )
            } else {
                tr(
                    "This card or its driver does not offer it.",
                    "Bu kart veya sürücüsü sunmuyor.",
                )
            },
        ),
        (
            tr("AMD FSR 2 and later", "AMD FSR 2 ve sonrası"),
            tr(
                "Needs motion data that REngine does not draw yet. FSR 1 works without it. Choose a resolution below 100% to use it.",
                "REngine’in henüz çizmediği hareket verisi gerekir. FSR 1 onsuz çalışır. Kullanmak için %100’ün altında bir çözünürlük seçin.",
            ),
        ),
        (
            "Apple MetalFX",
            if cfg!(target_vendor = "apple") {
                tr(
                    "The drawing library of REngine does not give access to it.",
                    "REngine’in çizim kitaplığı buna erişim vermiyor.",
                )
            } else {
                tr(
                    "Only on Apple computers.",
                    "Yalnızca Apple bilgisayarlarda.",
                )
            },
        ),
    ];
    let title = tr(
        "Why there is no DLSS or ray tracing",
        "DLSS ve ışın izleme neden yok?",
    );
    let list = CollapsingHeader::new(title).id_salt("graphics-absent");
    let shown = list.show(ui, |ui| {
        for (name, reason) in rows {
            ui.label(name);
            ui.label(note(reason));
            ui.add_space(2.);
        }
    });
    follow(shown.header_response);
}

/// One setting: its title, its control and a line about what it costs.
fn option(
    ui: &mut Ui,
    id: &str,
    title: &str,
    cost: &str,
    measured: Option<f32>,
    control: impl FnOnce(&mut Ui),
) {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 3.;
        if ui.available_width() < ROOMY {
            ui.label(title);
            ui.push_id(id, control);
        } else {
            let r = row(ui, 34.);
            label(ui.painter(), r.left_center(), title, 14., theme().text);
            let side = Rect::from_min_max(pos2(r.right() - CONTROL, r.top()), r.max);
            let layout = Layout::left_to_right(Align::Center);
            let builder = UiBuilder::new().id_salt(id).max_rect(side).layout(layout);
            control(&mut ui.new_child(builder));
        }
        ui.horizontal_wrapped(|ui| {
            ui.label(note(cost));
            if let Some(time) = measured {
                let text = fill(
                    tr("Measured: {n} per frame", "Ölçülen: kare başına {n}"),
                    [("{n}", &milliseconds(time, 2))],
                );
                ui.label(RichText::new(text).size(12.).color(CYAN));
            }
        });
    });
    ui.add_space(5.);
}

/// A slider that hands over its value once, when the person lets go of it. Every step on the
/// way would create the pictures of the scene anew.
fn slide(
    ui: &mut Ui,
    title: &str,
    held: &mut Option<u8>,
    value: &mut u8,
    range: std::ops::RangeInclusive<u8>,
) {
    let mut now = held.unwrap_or(*value);
    ui.spacing_mut().slider_width = (ui.available_width() - 62.).clamp(100., CONTROL);
    let slider = Slider::new(&mut now, range)
        .prefix(tr("", "%"))
        .suffix(tr("%", ""))
        .update_while_editing(false);
    let hit = follow(ui.add(slider));
    hit.widget_info(|| WidgetInfo::slider(ui.is_enabled(), f64::from(now), title));
    *held = hit.dragged().then_some(now);
    if hit.drag_stopped() || hit.changed() && !hit.dragged() {
        *value = now;
    }
}

/// Exclusive options side by side. Unavailable ones stay in sight, crossed out.
fn segments<T: Copy + PartialEq>(
    ui: &mut Ui,
    title: &str,
    items: &[(T, &str, bool)],
    current: &mut T,
) {
    let size = vec2(ui.available_width().min(CONTROL), 34.);
    let r = ui.allocate_exact_size(size, Sense::hover()).0;
    let p = ui.painter().clone();
    p.rect(
        r,
        8,
        theme().inset,
        (1., theme().border),
        StrokeKind::Inside,
    );
    let width = r.width() / items.len().max(1) as f32;
    let mut picked = None;
    for (i, &(value, text, offered)) in items.iter().enumerate() {
        let left = r.left() + width * i as f32;
        let item = Rect::from_min_size(pos2(left, r.top()), vec2(width, r.height())).shrink(3.);
        let selected = value == *current;
        let name = format!("{title}: {text}");
        let mut color = theme().dim;
        if offered {
            let hit = choice(ui, item, i, &name, selected);
            color = match (selected, hit.hovered()) {
                (true, _) => CYAN,
                (false, true) => theme().text,
                (false, false) => theme().mid,
            };
            if selected || hit.hovered() {
                p.rect_filled(item, 6, if selected { ACTIVE } else { HOVER });
            }
            if hit.clicked() {
                picked = Some(value);
            }
        } else {
            let hit = ui.interact(item, ui.id().with(i), Sense::hover());
            hit.widget_info(|| {
                WidgetInfo::selected(WidgetType::SelectableLabel, false, selected, &name)
            });
        }
        let text = p.layout_no_wrap(text.into(), FontId::proportional(13.), color);
        let place = Align2::CENTER_CENTER.anchor_size(item.center(), text.size());
        p.galley(place.min, text, color);
        if !offered {
            p.hline(place.x_range().expand(2.), place.center().y, (1., color));
        }
    }
    if let Some(value) = picked {
        *current = value;
    }
}

/// One of several exclusive rows with a second line. Returns whether it was chosen now.
fn radio(ui: &mut Ui, id: impl std::hash::Hash, title: &str, detail: &str, selected: bool) -> bool {
    let r = row(ui, 46.);
    let hit = choice(ui, r, id, title, selected);
    let p = ui.painter().with_clip_rect(r.intersect(ui.clip_rect()));
    let edge = match (selected, hit.hovered()) {
        (true, _) => CYAN,
        (false, true) => theme().mid,
        (false, false) => theme().field,
    };
    if selected || hit.hovered() {
        p.rect_filled(r, 7, if selected { ACTIVE } else { HOVER });
    }
    dot(&p, r.left_center() + vec2(18., 0.), selected, edge);
    let color = if selected { CYAN } else { theme().text };
    label(&p, r.left_center() + vec2(36., -9.), title, 14., color);
    let color = if selected { TEXT } else { theme().mid };
    label(&p, r.left_center() + vec2(36., 10.), detail, 12., color);
    hit.clicked() && !selected
}
