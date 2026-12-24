//! The Graphics page of the settings and the numbers in the viewport.

use egui::{MouseWheelUnit, Vec2};

use super::*;
use crate::{
    Notice,
    graphics::{
        Active, Api, Card, CardId, Command, Kind, Level, Memory, Numbers, Quality, Settings,
        Shadows, Support, Upscaler, View, Work,
    },
    panels::Dialog,
};

const FAST: &str = "NVIDIA GeForce RTX 5070";
const BUILT_IN: &str = "AMD Radeon(TM) Graphics";

fn support(api: Api, samples: &[u32]) -> Support {
    Support {
        api,
        driver: "591.44".into(),
        samples: samples.into(),
        timing: true,
        rays: api == Api::Vulkan,
    }
}

fn id(vendor: u32, device: u32, name: &str) -> CardId {
    CardId {
        vendor,
        device,
        name: name.into(),
    }
}

/// A computer with a separate card and one in the processor that lacks Vulkan.
pub(super) fn computer() -> View {
    let fast = id(0x10de, 0x2f04, FAST);
    let built_in = id(0x1002, 0x13c0, BUILT_IN);
    View {
        active: Some(Active {
            card: fast.clone(),
            kind: Kind::Discrete,
            support: support(Api::Vulkan, &[1, 2, 4, 8]),
            quality: Quality::default(),
        }),
        cards: Some(vec![
            Card {
                id: fast,
                kind: Kind::Discrete,
                apis: vec![
                    support(Api::Vulkan, &[1, 2, 4, 8]),
                    support(Api::Dx12, &[1, 2, 4, 8]),
                ],
            },
            Card {
                id: built_in,
                kind: Kind::Integrated,
                apis: vec![support(Api::Dx12, &[1, 4])],
            },
        ]),
        screen: Some(165),
        numbers: Some(Numbers {
            frames: 143,
            fps: 143.4,
            frame: 6.94,
            slow: 9.81,
            processor: Some(1.25),
            work: Some(Work {
                shadows: 0.31,
                scene: 1.42,
                finish: 0.07,
            }),
            inner: [1600, 900],
            outer: [1600, 900],
            recent: (0..120).map(|i| 6.5 + (i % 7) as f32 * 0.4).collect(),
        }),
        memory: Some(Memory {
            used: Some(412 << 20),
            all: Some(3 << 30),
            total: Some(12_282 << 20),
        }),
        ..View::default()
    }
}

fn key(key: egui::Key) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    }
}

/// The settings dialog at its Graphics page.
fn opened(view: View) -> Harness {
    let mut app = Harness::default();
    app.home.graphics = view;
    app.open_graphics();
    app
}

impl Harness {
    fn open_graphics(&mut self) {
        self.panels.open_settings(&self.assistant);
        for _ in 0..3 {
            self.frame(vec![]);
        }
        let turkish = self.assistant.settings.user.turkish;
        let [general, page] = if turkish {
            ["Genel", "Grafik"]
        } else {
            ["General", "Graphics"]
        };
        // Narrow windows show one page name in a list instead of the navigation.
        if !self.labels.iter().any(|(text, _)| text == page) {
            self.press_label(general);
        }
        self.press_label(page);
        self.panels.take_graphics_command();
        for _ in 0..3 {
            self.frame(vec![]);
        }
    }

    fn command(&mut self) -> Option<Command> {
        self.panels.take_graphics_command()
    }

    /// Settings that the page asks for, applied like the controller does it.
    fn applied(&mut self) -> Option<Settings> {
        match self.command() {
            Some(Command::Apply(settings)) => {
                self.home.graphics.settings = settings.clone();
                if let Some(numbers) = &mut self.home.graphics.numbers {
                    let scale = u32::from(settings.quality.scale);
                    numbers.inner = numbers.outer.map(|side| (side * scale).div_ceil(100));
                }
                Some(settings)
            }
            _ => None,
        }
    }

    fn in_view(&self, text: &str) -> bool {
        self.visible.iter().any(|(label, _)| label.contains(text))
    }

    fn scroll(&mut self, by: f32) {
        let size = self.size.unwrap_or(vec2(1024., 680.));
        let over = Pos2::ZERO + size * vec2(0.62, 0.5);
        self.frame(vec![
            Event::PointerMoved(over),
            Event::MouseWheel {
                unit: MouseWheelUnit::Point,
                delta: vec2(0., by),
                modifiers: Modifiers::NONE,
            },
        ]);
        for _ in 0..12 {
            self.frame(vec![]);
        }
    }

    /// Scroll until a text is completely in sight.
    fn reveal(&mut self, text: &str) -> Rect {
        self.reveal_where(text, |label| label == text)
    }

    fn reveal_where(&mut self, name: &str, wanted: impl Fn(&str) -> bool) -> Rect {
        self.scroll(10_000.);
        for _ in 0..60 {
            let found = self.visible.iter().rev().find(|(label, _)| wanted(label));
            if let Some((_, rect)) = found {
                return *rect;
            }
            self.scroll(-90.);
        }
        let all: Vec<_> = self.visible.iter().map(|(label, _)| label).collect();
        assert!(all.is_empty(), "{name} not in {all:?}");
        Rect::NOTHING
    }

    /// Press the Tab key. Returns the control that has the focus afterwards.
    fn tab(&mut self) -> Option<egui::Response> {
        self.frame(vec![key(egui::Key::Tab)]);
        for _ in 0..24 {
            self.frame(vec![]);
        }
        let focused = self.ctx.memory(|memory| memory.focused())?;
        self.ctx.read_response(focused)
    }

    fn pick(&mut self, text: &str) {
        let place = self.reveal(text).center();
        self.click(place);
    }

    /// An option of a row, because "Off" and "High" stand in several of them.
    fn pick_in(&mut self, row: &str, text: &str) {
        let row = self.reveal(row);
        let near = |rect: &Rect| (rect.center().y - row.center().y).abs() < 20.;
        let found = self
            .visible
            .iter()
            .find(|(label, rect)| label == text && near(rect));
        assert!(found.is_some(), "no {text} beside the title");
        let place = found.map_or(Pos2::ZERO, |(_, rect)| rect.center());
        self.click(place);
    }
}

#[test]
fn the_page_names_the_card_and_its_measured_numbers_in_both_languages() {
    for (turkish, texts) in [
        (
            false,
            [
                "Vulkan  ·  Separate card  ·  Driver 591.44",
                "Slowest 1% 9.8 ms",
                "CPU 1.25 ms",
                "All programs 3.0 GB / 12 GB",
                "Last 120 frames",
                "Measured: 0.31 ms per frame",
            ],
        ),
        (
            true,
            [
                "Vulkan  ·  Ayrı ekran kartı  ·  Sürücü 591.44",
                "En yavaş %1 9.8 ms",
                "İşlemci 1.25 ms",
                "Tüm programlar 3.0 GB / 12 GB",
                "Son 120 kare",
                "Ölçülen: kare başına 0.31 ms",
            ],
        ),
    ] {
        let mut app = Harness::default();
        app.assistant.settings.user.turkish = turkish;
        app.home.graphics = computer();
        app.open_graphics();
        for text in [FAST, "143", "6.9 ms", "1.80 ms", "412 MB"]
            .iter()
            .chain(&texts)
        {
            app.reveal(text);
        }
    }
}

#[test]
fn values_that_the_driver_does_not_tell_stay_empty() {
    let mut view = computer();
    view.memory = None;
    if let Some(active) = &mut view.active {
        active.support.timing = false;
    }
    if let Some(numbers) = &mut view.numbers {
        numbers.work = None;
        numbers.processor = None;
    }
    let mut app = opened(view);
    app.reveal("VRAM");
    let empty = |app: &Harness, text: &str| {
        let all = app.visible.iter().filter(|(label, _)| label == text);
        all.count()
    };
    assert_eq!(empty(&app, "—"), 2);
    assert_eq!(empty(&app, "This driver cannot tell"), 2);
    // No option may show a measured cost either.
    app.reveal("Shadows");
    assert!(
        !app.labels
            .iter()
            .any(|(text, _)| text.starts_with("Measured"))
    );
    app.home.graphics = View::default();
    app.reveal("No graphics card in use yet");
    assert_eq!(empty(&app, "—"), 4);
    // Only what the card has is known, for example without the driver of the manufacturer.
    app.home.graphics = computer();
    app.home.graphics.memory = Some(Memory {
        total: Some(12 << 30),
        ..Memory::default()
    });
    app.reveal("Card has 12 GB");
    assert_eq!(empty(&app, "—"), 1);
}

#[test]
fn a_level_applies_at_once_and_a_single_option_makes_it_custom() {
    let mut app = opened(computer());
    app.reveal("Suggested for this computer: High");
    app.pick("Medium");
    let settings = app.applied().unwrap_or_default();
    assert_eq!(settings.quality, Level::Medium.quality());
    assert!(app.panels.take_request().is_none());
    app.reveal(
        "Draws 1232 × 693 instead of 1600 × 900 pixels (59%). Nothing changes the speed more.",
    );
    assert!(!app.in_view("Custom"));
    app.pick_in("Shadows", "Off");
    let settings = app.applied().unwrap_or_default();
    assert_eq!(
        settings.quality,
        Quality {
            shadows: Shadows::Off,
            ..Level::Medium.quality()
        }
    );
    app.reveal("Custom");
    app.reveal("The sun casts no shadows, which costs nothing.");
}

#[test]
fn every_option_changes_only_itself() {
    let mut view = computer();
    view.settings.quality.scale = 77;
    let start = view.settings.clone();
    let mut app = opened(view);
    let quality = |change: fn(&mut Quality)| {
        let mut settings = start.clone();
        change(&mut settings.quality);
        settings
    };
    let with = |change: fn(&mut Settings)| {
        let mut settings = start.clone();
        change(&mut settings);
        settings
    };
    for (row, option, expected) in [
        (
            "Enlarging",
            "Simple",
            quality(|q| q.upscaler = Upscaler::Bilinear),
        ),
        ("Smooth edges", "8×", quality(|q| q.samples = 8)),
        ("Smooth edges", "Off", quality(|q| q.samples = 1)),
        ("Shadows", "High", quality(|q| q.shadows = Shadows::High)),
        ("Frame limit (FPS)", "144", with(|s| s.limit = Some(144))),
        ("Frame limit (FPS)", "165", with(|s| s.limit = Some(165))),
        ("Frame limit (FPS)", "Off", with(|s| s.limit = None)),
        (
            "Interface",
            "Direct3D 12",
            with(|s| s.api = Some(Api::Dx12)),
        ),
    ] {
        app.pick_in(row, option);
        assert_eq!(
            app.command(),
            Some(Command::Apply(expected)),
            "{row} {option}"
        );
        // What is chosen already sends nothing.
        app.frame(vec![]);
        assert_eq!(app.command(), None);
    }
    for (option, expected) in [
        ("Vertical sync", with(|s| s.vsync = false)),
        ("Numbers in the 3D view", with(|s| s.overlay = true)),
        (FAST, with(|s| s.card = Some(id(0x10de, 0x2f04, FAST)))),
        (
            BUILT_IN,
            with(|s| s.card = Some(id(0x1002, 0x13c0, BUILT_IN))),
        ),
    ] {
        let place = if option == FAST {
            // The first one is the title of the page.
            app.reveal(BUILT_IN).center() - vec2(0., 50.)
        } else {
            app.reveal(option).center()
        };
        app.click(place);
        assert_eq!(app.command(), Some(Command::Apply(expected)), "{option}");
    }
}

#[test]
fn a_slider_sends_one_change_when_it_is_released() {
    let mut app = opened(computer());
    let title = app.reveal("Resolution");
    // The control stands at the right end of the page.
    let right = app.reveal("100%").left() - 24.;
    let from = pos2(right, title.center().y);
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    app.frame(vec![Event::PointerMoved(from), button(from, true)]);
    for step in 1..6 {
        app.frame(vec![Event::PointerMoved(
            from - vec2(20. * step as f32, 0.),
        )]);
        assert_eq!(app.command(), None, "sent during the drag");
    }
    // The text already tells what the value under the pointer would draw.
    assert!(
        app.labels
            .iter()
            .any(|(text, _)| text.contains("instead of 1600 × 900"))
    );
    app.frame(vec![button(from - vec2(100., 0.), false)]);
    let settings = app.applied().unwrap_or_default();
    assert!((60..95).contains(&settings.quality.scale), "{settings:?}");
    for _ in 0..3 {
        app.frame(vec![]);
        assert_eq!(app.command(), None);
    }
    // The keyboard changes the value step by step.
    let before = settings.quality.scale;
    let slider = (0..40).find_map(|_| {
        let control = app.tab()?;
        // The page moves when the Tab key leaves the part in sight.
        let (_, title) = app.visible.iter().find(|(text, _)| text == "Resolution")?;
        let beside = (control.rect.center().y - title.center().y).abs() < 6.;
        (beside && control.rect.width() > 100.).then_some(control)
    });
    assert!(slider.is_some(), "the Tab key does not reach the slider");
    for step in 1..3 {
        app.frame(vec![key(egui::Key::ArrowLeft)]);
        let after = app.applied().unwrap_or_default().quality.scale;
        assert_eq!(after, before - step);
    }
}

#[test]
fn unavailable_options_are_in_sight_with_their_reason_but_cannot_be_chosen() {
    let mut view = computer();
    let card = id(0x1002, 0x13c0, BUILT_IN);
    view.settings.card = Some(card.clone());
    view.settings.quality.samples = 8;
    view.active = Some(Active {
        card,
        kind: Kind::Integrated,
        support: support(Api::Dx12, &[1, 4]),
        quality: Quality::default(),
    });
    let mut app = opened(view);
    app.reveal("More samples smooth the edges, but take more memory and time. AMD Radeon(TM) Graphics cannot do 2×, 8× with Direct3D 12.");
    for option in ["2×", "8×"] {
        app.pick_in("Smooth edges", option);
        assert_eq!(app.command(), None, "{option}");
    }
    app.reveal("The picture is the same. Only drawing starts again, the project stays open. AMD Radeon(TM) Graphics does not offer Vulkan.");
    app.pick_in("Interface", "Vulkan");
    assert_eq!(app.command(), None);
    // The wish for a better card stays when something else changes.
    app.pick_in("Shadows", "Low");
    let settings = app.applied().unwrap_or_default();
    assert_eq!(settings.quality.samples, 8);
    assert_eq!(settings.quality.shadows, Shadows::Low);
}

#[test]
fn another_card_never_starts_with_an_interface_that_it_does_not_have() {
    let mut view = computer();
    view.settings.api = Some(Api::Vulkan);
    let mut app = opened(view);
    app.pick(BUILT_IN);
    let settings = app.applied().unwrap_or_default();
    assert_eq!(settings.card, Some(id(0x1002, 0x13c0, BUILT_IN)));
    assert_eq!(settings.api, None);
    app.home.graphics.settings.api = Some(Api::Dx12);
    app.pick("The fastest card of this computer");
    let settings = app.applied().unwrap_or_default();
    assert_eq!((settings.card, settings.api), (None, Some(Api::Dx12)));
}

#[test]
fn a_failed_start_names_both_devices_and_can_be_tried_again() {
    let mut view = computer();
    view.settings.card = Some(id(0x1002, 0x13c0, BUILT_IN));
    view.reason = Some("no graphics card works with Direct3D 12".into());
    let settings = view.settings.clone();
    let mut app = opened(view);
    app.reveal(
        "AMD Radeon(TM) Graphics could not be started. NVIDIA GeForce RTX 5070 draws instead.",
    );
    app.reveal("Reason: no graphics card works with Direct3D 12");
    app.pick("Try again");
    assert_eq!(app.command(), Some(Command::Apply(settings)));
    // The message waits while the next attempt runs.
    app.home.graphics.busy = true;
    app.scroll(10_000.);
    app.reveal("Starting the graphics card…");
    assert!(!app.in_view("could not be started"));
    app.home.graphics.busy = false;
    app.home.graphics.settings.card = Some(id(0x8086, 1, "Removed card"));
    app.reveal("Removed card is not in this computer. NVIDIA GeForce RTX 5070 draws instead.");
    app.home.graphics.settings.card = None;
    app.home.graphics.settings.api = Some(Api::Dx12);
    app.reveal("Direct3D 12 could not be started. Vulkan is used instead.");
}

#[test]
fn a_card_that_failed_on_trial_is_named_with_the_reason() {
    let mut view = computer();
    let text = "The new card or interface failed, so the previous one is in use again.";
    view.notice = Some(Notice::error(text));
    view.reason = Some("GPU failure: swapchain creation".into());
    let mut app = opened(view);
    app.reveal(text);
    app.reveal("Reason: GPU failure: swapchain creation");
    assert!(!app.in_view("Try again"), "the wanted card draws");
    app.assistant.settings.user.turkish = true;
    app.panels.open_settings(&app.assistant);
    app.reveal("Yeni kart veya arabirim çalışmadı, önceki yeniden kullanılıyor.");
    app.reveal("Neden: ekran kartı hatası: swapchain creation");
}

#[test]
fn a_change_of_the_card_moves_no_entry_of_the_list() {
    let mut app = opened(computer());
    app.reveal(BUILT_IN);
    let place = |app: &Harness| {
        let found = app.visible.iter().find(|(label, _)| label == BUILT_IN);
        found.map(|(_, rect)| rect.top())
    };
    let before = place(&app);
    app.home.graphics.busy = true;
    for _ in 0..3 {
        app.frame(vec![]);
    }
    // A line of text is more than ten times as high as what the rounding of a page changes.
    let moved = before.zip(place(&app)).map(|(a, b)| (a - b).abs());
    assert!(moved.is_some_and(|by| by < 2.), "{moved:?}");
    app.reveal("Wait until the new card has started.");
}

#[test]
fn a_new_card_asks_for_an_answer_inside_and_outside_the_settings() {
    let mut view = computer();
    view.trial = Some(12);
    let mut app = opened(view);
    app.reveal("Otherwise the previous card and interface return in 12 s.");
    app.reveal("First answer whether the picture looks right.");
    // The cards stand at the end of the page. The question stays in sight there as well.
    app.scroll(-10_000.);
    assert!(app.in_view("Why there is no DLSS or ray tracing"));
    assert!(app.in_view("Does the picture look right?") && app.in_view("Keep it"));
    app.pick(BUILT_IN);
    assert_eq!(app.command(), None, "a second change during the question");
    app.pick("Keep it");
    assert_eq!(app.command(), Some(Command::Keep));
    app.pick("Go back now");
    assert_eq!(app.command(), Some(Command::Back));
    app.panels.dialog = None;
    app.frame(vec![]);
    for (text, command) in [("Keep it", Command::Keep), ("Go back now", Command::Back)] {
        app.press_label(text);
        assert_eq!(app.command(), Some(command));
    }
    app.home.graphics.trial = None;
    app.frame(vec![]);
    app.frame(vec![]);
    assert!(!app.in_view("Keep it"));
}

#[test]
fn the_footer_resets_to_the_suggestion_and_never_saves_the_other_pages() {
    let mut app = opened(computer());
    app.press_label("Reset defaults");
    assert!(!app.in_view("User settings"));
    app.press_label("Graphics settings");
    assert_eq!(app.command(), Some(Command::Reset));
    app.target("Changes apply at once");
    app.press_label("Done");
    assert!(app.panels.dialog.is_none());
    assert!(app.panels.take_request().is_none());
    // Unsaved changes of another page keep their own buttons.
    app.open_graphics();
    app.press_label("General");
    app.press_label("Kanat · High contrast");
    app.press_label("Graphics");
    app.target("Unsaved changes");
    app.press_label("Save settings");
    assert!(matches!(
        app.panels.take_request(),
        Some(crate::Request::SaveSettings(settings)) if settings.user.high_contrast
    ));
}

#[test]
fn the_page_asks_for_the_cards_only_while_nobody_knows_them() {
    let mut view = computer();
    view.cards = None;
    let mut app = Harness::default();
    app.home.graphics = view;
    app.frame(vec![]);
    assert_eq!(app.command(), None, "searched without a visible page");
    app.open_graphics();
    assert_eq!(app.command(), Some(Command::Search));
    app.reveal("Looking for graphics cards…");
    app.command();
    // An own change is more important than the search.
    app.pick("Medium");
    assert!(matches!(app.command(), Some(Command::Apply(_))));
    app.home.graphics.cards = Some(vec![]);
    app.frame(vec![]);
    assert_eq!(app.command(), None);
    app.pick("Search again");
    assert_eq!(app.command(), Some(Command::Search));
    app.reveal("No graphics card with a working driver was found. Install the driver of its manufacturer and search again.");
}

#[test]
fn a_skipped_interface_can_be_tried_again_even_if_no_card_lists_it() {
    let skipped =
        "Vulkan is skipped, because the last start with it did not finish. Choose it to try again.";
    let mut view = computer();
    view.skipped = vec![Api::Vulkan];
    // Its driver was not asked, so the search knows nothing about it.
    for card in view.cards.iter_mut().flatten() {
        card.apis.retain(|support| support.api != Api::Vulkan);
    }
    if let Some(active) = &mut view.active {
        active.support = support(Api::Dx12, &[1, 2, 4, 8]);
    }
    let mut app = opened(view);
    app.reveal(skipped);
    // Another card alone is no wish for the interface that failed.
    app.pick(BUILT_IN);
    let settings = app.applied().unwrap_or_default();
    assert_eq!(settings.api, None);
    app.pick_in("Interface", "Vulkan");
    let settings = app.applied().unwrap_or_default();
    assert_eq!(settings.api, Some(Api::Vulkan));
    // Now the message at the top speaks about it and offers the next attempt.
    app.frame(vec![]);
    app.home.graphics.settings.card = None;
    app.reveal("Vulkan could not be started. Direct3D 12 is used instead.");
    app.reveal("Reason: the last start with it did not finish");
    app.pick("Try again");
    assert!(matches!(
        app.command(),
        Some(Command::Apply(settings)) if settings.api == Some(Api::Vulkan)
    ));
    app.scroll(-10_000.);
    assert!(!app.in_view(skipped));
    app.home.graphics.settings.card = Some(id(0x10de, 0x2f04, FAST));
    app.pick("The fastest card of this computer");
    assert_eq!(app.applied().unwrap_or_default().api, None);
}

#[test]
fn the_tab_key_reaches_every_control_and_brings_it_into_sight() {
    let mut app = opened(computer());
    let mut found = vec![];
    for _ in 0..60 {
        let Some(control) = app.tab() else { continue };
        let whole = control
            .interact_rect
            .expand(0.5)
            .contains_rect(control.rect);
        assert!(
            whole,
            "{:?} is cut off: {:?}",
            control.rect, control.interact_rect
        );
        if found.iter().any(|(id, _)| *id == control.id) {
            break;
        }
        let inside = |(text, place): &(String, Rect)| {
            control.rect.contains(place.center()).then(|| text.clone())
        };
        let text = app.visible.iter().rev().find_map(inside);
        found.push((control.id, text.unwrap_or_default()));
    }
    // 7 pages and the X, 4 levels, the resolution with its number, 4 + 4 options, 7 limits,
    // 2 switches, "Search again", 3 cards, 3 interfaces, the reasons and 2 buttons below.
    // egui itself also stops at the scrolled part and at its bar.
    let names: Vec<_> = found.iter().map(|(_, name)| name).collect();
    assert_eq!(
        found.len(),
        8 + 4 + 2 + 8 + 7 + 2 + 1 + 3 + 3 + 1 + 2 + 2,
        "{names:?}"
    );
}

#[test]
fn missing_techniques_have_reasons_instead_of_switches() {
    for (vendor, name, rays, dlss, tracing) in [
        (
            0x10de,
            FAST,
            true,
            "This card could use it.",
            "This card could do it",
        ),
        (
            0x1002,
            BUILT_IN,
            false,
            "Needs an NVIDIA RTX card.",
            "This card or its driver",
        ),
        (
            0x10de,
            "NVIDIA GeForce GTX 1060",
            false,
            "Needs an NVIDIA RTX card.",
            "This card or its driver",
        ),
    ] {
        let mut view = computer();
        if let Some(active) = &mut view.active {
            active.card = id(vendor, 1, name);
            active.support.rays = rays;
        }
        let mut app = opened(view);
        assert!(
            !app.labels
                .iter()
                .any(|(text, _)| text.contains("DLSS") && text.contains("NVIDIA"))
        );
        app.pick("Why there is no DLSS or ray tracing");
        for _ in 0..12 {
            app.frame(vec![]);
        }
        // Direct3D 12 does not offer it here. That says nothing about the card.
        let other = id(0x10de, 0x2f04, FAST);
        if let Some(active) = app.home.graphics.active.as_mut().filter(|_| rays) {
            active.card = other;
            active.support = support(Api::Dx12, &[1, 4]);
        }
        for (title, start) in [
            ("NVIDIA DLSS", dlss),
            ("Ray tracing (RTX)", tracing),
            ("AMD FSR 2 and later", "Needs motion data"),
            (
                "Apple MetalFX",
                if cfg!(target_vendor = "apple") {
                    "The drawing"
                } else {
                    "Only on Apple"
                },
            ),
        ] {
            app.pick(title);
            assert_eq!(app.command(), None, "{title} is not a switch");
            app.reveal_where(start, |text| text.starts_with(start));
        }
    }
}

#[test]
fn feedback_of_the_controller_is_translated() {
    let mut app = Harness::turkish();
    app.home.graphics = computer();
    app.home.graphics.notice = Some(Notice::error(
        "Could not save the graphics settings. Check the local settings directory.",
    ));
    app.home.graphics.settings.api = Some(Api::Dx12);
    app.open_graphics();
    app.reveal("Grafik ayarları kaydedilemedi. Yerel ayarlar klasörünü kontrol edin.");
    for (reason, turkish) in [
        (
            "no graphics card works with Direct3D 12",
            "Neden: Direct3D 12 ile çalışan bir ekran kartı yok",
        ),
        (
            "the graphics card stopped responding: device hung",
            "Neden: ekran kartı yanıt vermeyi bıraktı: device hung",
        ),
        (
            "The graphics driver did not answer in time.",
            "Neden: Grafik sürücüsü zamanında yanıt vermedi.",
        ),
        ("0x887A0005", "Neden: 0x887A0005"),
    ] {
        app.home.graphics.reason = Some(reason.into());
        app.reveal(turkish);
    }
    // The title of the window while no picture can be drawn.
    assert_eq!(
        crate::localize("Close again to save and quit", true),
        "Kaydedip çıkmak için yeniden kapatın"
    );
}

/// Texts of the page are readable at every size: nothing leaves the dialog to the side and
/// no text lies on another one.
#[test]
fn the_page_fits_small_windows_large_ones_and_both_languages() {
    for size in [
        [330., 480.],
        [390., 800.],
        [600., 420.],
        [760., 500.],
        [1024., 680.],
        [1920., 1080.],
    ] {
        for (turkish, high_contrast) in [(false, false), (true, false), (true, true)] {
            let mut app = Harness {
                size: Some(Vec2::from(size)),
                ..Harness::default()
            };
            app.assistant.settings.user.turkish = turkish;
            app.assistant.settings.user.high_contrast = high_contrast;
            let mut view = computer();
            view.settings.quality.scale = 67;
            view.settings.card = Some(id(0x1002, 0x13c0, BUILT_IN));
            view.trial = Some(15);
            view.skipped = vec![Api::Vulkan];
            view.reason = Some("no graphics card works with Direct3D 12".into());
            app.home.graphics = view;
            app.open_graphics();
            let width = (size[0] - 36.).clamp(300., 870.);
            let sides = (size[0] - width) / 2. ..=(size[0] + width) / 2.;
            let mut last = String::new();
            for _ in 0..60 {
                let start = app
                    .lines
                    .iter()
                    .rposition(|(text, _)| text == "Ayarlar" || text == "Settings");
                let page = &app.lines[start.unwrap_or_default()..];
                for (i, (text, rect)) in page.iter().enumerate() {
                    assert!(
                        sides.contains(&rect.left()) && sides.contains(&rect.right()),
                        "{text} leaves the dialog at {size:?}: {rect:?}"
                    );
                    for (other, place) in &page[i + 1..] {
                        assert!(
                            !rect.shrink(1.5).intersects(place.shrink(1.5)),
                            "{text} and {other} overlap at {size:?} {turkish}: {rect:?} {place:?}"
                        );
                    }
                }
                let shown = format!("{:?}", page);
                if shown == last {
                    break;
                }
                last = shown;
                app.scroll(-120.);
            }
        }
    }
}

#[test]
fn numbers_in_the_viewport_are_optional_and_keep_clear_of_the_tools() {
    let mut app = Harness::default();
    app.home.graphics = computer();
    app.frame(vec![]);
    assert!(!app.in_view("FPS"));
    app.home.graphics.settings.overlay = true;
    for width in [900., 1024., 1360., 1920.] {
        for playing in [false, true] {
            app.size = Some(vec2(width, 640.));
            app.playing = playing;
            app.frame(vec![]);
            let viewport = app.frame(vec![]).viewport.rect;
            let find = |text: &str| {
                let found = app.visible.iter().find(|(label, _)| label == text);
                found.map_or(Rect::NOTHING, |(_, rect)| *rect)
            };
            let first = find("143 FPS   6.9 ms");
            let second = find("Scene (GPU) 1.80 ms   VRAM 412 MB");
            assert!(
                viewport.contains_rect(first) && viewport.contains_rect(second),
                "{width} {playing}"
            );
            for (text, rect) in &app.visible {
                if viewport.contains_rect(*rect) && !text.contains("FPS") && !text.contains("VRAM")
                {
                    let both = first.union(second).expand(8.);
                    assert!(
                        !both.intersects(*rect),
                        "{text} at {width} {playing}: {rect:?} {both:?}"
                    );
                }
            }
        }
    }
    app.home.graphics.memory = None;
    if let Some(numbers) = &mut app.home.graphics.numbers {
        numbers.work = None;
    }
    app.frame(vec![]);
    assert!(app.in_view("Scene (GPU) —   VRAM —"));
    app.home.graphics.numbers = None;
    app.frame(vec![]);
    assert!(app.in_view("Measuring…"));
}

#[test]
fn the_graphics_dialog_closes_with_escape() {
    let mut app = opened(computer());
    app.frame(vec![key(egui::Key::Escape)]);
    assert!(!matches!(app.panels.dialog, Some(Dialog::Settings)));
}
