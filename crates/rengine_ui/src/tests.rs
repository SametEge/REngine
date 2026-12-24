//! Exercise real egui hit testing without a display or GPU device.

use egui::{Context, Event, Modifiers, PointerButton, Pos2, RawInput, Rect, TextureId, pos2, vec2};
use rengine_core::{OpBatch, ProjectSnapshot};

use crate::{Action, PanelModel, PanelOutput, Panels};

mod connect;
mod export;
mod graphics;
mod room;

#[test]
fn kanat_icon_is_transparent_and_theme_text_is_legible() -> Result<(), &'static str> {
    use crate::controls::*;
    let icon = crate::app_icon().ok_or("invalid Kanat image")?;
    assert_eq!(icon.dimensions(), (64, 64));
    assert_eq!(icon.get_pixel(0, 0)[3], 0);
    assert!(
        icon.pixels()
            .any(|p| p[1] > 200 && p[2] > 230 && p[3] == 255)
    );
    let luminance = |c: egui::Color32| {
        let [r, g, b, _] = egui::Rgba::from(c).to_array();
        0.2126 * r + 0.7152 * g + 0.0722 * b
    };
    for (light, dark) in [
        (TEXT, PANEL),
        (DIM, PANEL),
        (CYAN, ACTIVE),
        (VIOLET, PURPLE_FILL),
        (VIOLET, INSET),
        (CYAN, INSET),
    ] {
        assert!((luminance(light) + 0.05) / (luminance(dark) + 0.05) >= 4.5);
    }
    // A box that is not ticked must still look like a box, and its tick must stand out.
    for high_contrast in [false, true] {
        let ctx = Context::default();
        configure(&ctx, high_contrast);
        let visuals = ctx.style().visuals.clone();
        let idle = visuals.widgets.inactive;
        for (light, dark) in [
            (idle.bg_fill, visuals.panel_fill),
            (idle.fg_stroke.color, idle.bg_fill),
        ] {
            let contrast = (luminance(light) + 0.05) / (luminance(dark) + 0.05);
            assert!(contrast >= 3., "{high_contrast} {light:?} {contrast}");
        }
    }
    Ok(())
}

#[test]
fn boxes_to_tick_and_choices_are_outlined_while_they_are_empty() {
    use crate::controls::{MARK, configure, pick, tick};
    let ctx = Context::default();
    configure(&ctx, false);
    let pass = ctx.run(RawInput::default(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            tick(ui, &mut false, "Sunlight");
            pick(ui, &mut 1, 2, "English");
        });
    });
    let shapes = || pass.shapes.iter().map(|s| &s.shape);
    let square = shapes().any(|s| {
        matches!(s, egui::Shape::Rect(r) if r.rect.width() < 20.
            && r.corner_radius.nw <= 3 && r.stroke.color == MARK && r.fill != MARK)
    });
    let ring = shapes()
        .any(|s| matches!(s, egui::Shape::Circle(c) if c.stroke.color == MARK && c.fill != MARK));
    assert!(square && ring, "{square} {ring}");
}

#[derive(Default)]
struct Harness {
    ctx: Context,
    panels: Panels,
    home: crate::hub::View,
    scene: ProjectSnapshot,
    playing: bool,
    labels: Vec<(String, Rect)>,
    /// Only the texts that nothing cuts off.
    visible: Vec<(String, Rect)>,
    /// Every line of these texts, because a text can go on behind the end of another one.
    lines: Vec<(String, Rect)>,
    size: Option<egui::Vec2>,
    assistant: crate::AssistantView,
    /// Texts that went to the clipboard, oldest first.
    copied: Vec<String>,
    /// Cards above the scene in the last pass, and the part of the screen that shows them.
    cards: Vec<(Rect, Rect)>,
}

impl Harness {
    fn turkish() -> Self {
        let mut app = Self::default();
        app.assistant.settings.user.turkish = true;
        app
    }
    fn frame(&mut self, events: Vec<Event>) -> PanelOutput {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(
                Pos2::ZERO,
                self.size.unwrap_or(vec2(1024., 680.)),
            )),
            modifiers: events
                .iter()
                .find_map(|event| match event {
                    Event::Key { modifiers, .. } => Some(*modifiers),
                    _ => None,
                })
                .unwrap_or_default(),
            events,
            ..Default::default()
        };
        self.ctx.begin_pass(input);
        let output = self.panels.show(
            &self.ctx,
            PanelModel {
                home: &self.home,
                assistant: &self.assistant,
                history: [false; 2],
                project: &self.scene,
                selected: self.scene.entities().keys().next().copied(),
                playing: self.playing,
                texture: TextureId::User(1),
                grid: true,
                status: None,
            },
        );
        self.visible.clear();
        self.lines.clear();
        let pass = self.ctx.end_pass();
        for command in pass.platform_output.commands {
            if let egui::OutputCommand::CopyText(text) = command {
                self.copied.push(text);
            }
        }
        let card = |s: &egui::epaint::ClippedShape| match &s.shape {
            egui::Shape::Rect(r) if r.corner_radius == 9.into() => Some((r.rect, s.clip_rect)),
            _ => None,
        };
        self.cards = pass.shapes.iter().filter_map(card).collect();
        self.cards.retain(|(r, _)| r.top() > 54.);
        self.labels = pass
            .shapes
            .into_iter()
            .filter_map(|s| {
                let egui::Shape::Text(t) = s.shape else {
                    return None;
                };
                let label = (
                    t.galley.text().trim().to_owned(),
                    // The text of a line that begins at the right lies left of its position.
                    t.galley.rect.translate(t.pos.to_vec2()),
                );
                if s.clip_rect.contains_rect(label.1) {
                    self.visible.push(label.clone());
                    self.lines.extend(t.galley.rows.iter().filter_map(|row| {
                        let (first, last) = (row.glyphs.first()?, row.glyphs.last()?);
                        let line =
                            Rect::from_x_y_ranges(first.pos.x..=last.max_x(), 0. ..=row.size.y);
                        Some((
                            row.text(),
                            line.translate(row.pos.to_vec2() + t.pos.to_vec2()),
                        ))
                    }));
                }
                Some(label)
            })
            .collect();
        output
    }
    fn target(&mut self, name: &str) -> Pos2 {
        self.frame(vec![]);
        self.frame(vec![]);
        let found = self.labels.iter().rev().find(|(label, _)| label == name);
        assert!(
            found.is_some(),
            "missing {name} in {:?}",
            self.labels.iter().map(|(l, _)| l).collect::<Vec<_>>()
        );
        let pos = found.map(|(_, r)| r.center()).unwrap_or_default();
        let size = self.size.unwrap_or(vec2(1024., 680.));
        assert!(
            Rect::from_min_size(Pos2::ZERO, size).contains(pos),
            "{name} off screen {pos:?}"
        );
        pos
    }
    fn press_label(&mut self, name: &str) {
        let pos = self.target(name);
        self.click(pos);
    }
    fn click(&mut self, pos: Pos2) -> PanelOutput {
        let button = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        self.frame(vec![Event::PointerMoved(pos), button(true)]);
        self.frame(vec![button(false)])
    }
}

#[test]
fn paid_review_requires_an_explicit_decision_and_escape_discards_it() {
    let mut app = Harness::default();
    app.assistant.review = Some(crate::Review {
        title: "Meshy will spend credits".into(),
        detail: "Generate a tower".into(),
        preview: false,
        confirm: "Spend credits",
    });
    app.frame(vec![]);
    app.frame(vec![]);
    assert!(matches!(
        app.panels.dialog,
        Some(crate::panels::Dialog::Review)
    ));
    assert!(app.panels.take_request().is_none());
    app.frame(vec![Event::Key {
        key: egui::Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    }]);
    assert!(matches!(
        app.panels.take_request(),
        Some(crate::Request::Cancel)
    ));
    assert!(app.panels.take_request().is_none());
}

#[test]
fn shortcuts_affect_edit_history_only_outside_play() {
    let mut app = Harness::default();
    let control = |key| Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::COMMAND,
    };
    let undo = || control(egui::Key::Z);
    app.frame(vec![]);
    assert_eq!(app.frame(vec![undo()]).actions, [Action::Undo]);
    // Ctrl+S also saves while a text field has the keyboard, but undo stays with the text.
    let field = app.target("Filter objects");
    app.click(field);
    assert!(app.ctx.wants_keyboard_input());
    assert!(app.frame(vec![undo()]).actions.is_empty());
    assert!(app.panels.take_project_command().is_none());
    app.frame(vec![control(egui::Key::S)]);
    assert!(matches!(
        app.panels.take_project_command(),
        Some(crate::hub::Command::Save)
    ));
    app.playing = true;
    assert!(app.frame(vec![undo()]).actions.is_empty());
}

#[test]
fn viewport_captures_drags_but_excludes_its_toolbar() {
    let mut app = Harness::default();
    let viewport = app.frame(vec![]).viewport;
    assert!(viewport.sense.senses_drag());
    assert!(viewport.rect.width() > 600. && viewport.rect.height() > 500.);
    let toolbar = app.click(viewport.rect.min + vec2(143., 28.));
    assert_eq!(toolbar.actions, [Action::ToggleGrid]);
    assert!(!toolbar.viewport.clicked());
    let scene = app.click(viewport.rect.center());
    assert!(scene.viewport.clicked());
    assert!(scene.actions.is_empty());
}

#[test]
fn edit_and_play_controls_emit_commands_without_mutating_the_project()
-> Result<(), Box<dyn std::error::Error>> {
    let mut app = Harness::default();
    let batch: OpBatch =
        serde_json::from_str(include_str!("../../../docs/examples/op-batch.json"))?;
    app.scene.apply(&batch)?;
    let initial = app.scene.clone();
    app.frame(vec![]);
    assert_eq!(app.click(pos2(552., 27.)).actions, [Action::TogglePlay]);
    app.playing = true;
    app.frame(vec![]);
    assert_eq!(app.click(pos2(472., 27.)).actions, [Action::TogglePlay]);
    assert_eq!(initial, app.scene);
    Ok(())
}

#[test]
fn the_search_field_of_the_inspector_stays_inside_its_panel()
-> Result<(), Box<dyn std::error::Error>> {
    let mut app = Harness::default();
    let batch: OpBatch =
        serde_json::from_str(include_str!("../../../docs/examples/op-batch.json"))?;
    app.scene.apply(&batch)?;
    app.frame(vec![]);
    let border = app.frame(vec![]).viewport.rect.right();
    let mut hints = app
        .labels
        .iter()
        .filter(|(label, _)| label == "Search properties");
    let (_, hint) = hints.next().ok_or("no field")?;
    // The text begins 8 points inside the field, like every text of the panel 12 points inside.
    assert!(hint.left() >= border + 20., "{hint:?} {border}");
    Ok(())
}

#[test]
fn only_the_visible_delete_button_deletes() -> Result<(), Box<dyn std::error::Error>> {
    let mut app = Harness {
        size: Some(vec2(1024., 1200.)),
        ..Harness::default()
    };
    let batch: OpBatch =
        serde_json::from_str(include_str!("../../../docs/examples/op-batch.json"))?;
    app.scene.apply(&batch)?;
    let id = app.scene.entities().keys().next().copied();
    let button = app.target("Delete object");
    for beside in [vec2(100., 0.), vec2(0., 24.), vec2(0., -24.)] {
        assert_eq!(app.click(button + beside).actions, [], "{beside:?}");
    }
    assert_eq!(
        app.click(button).actions,
        id.map(Action::Delete).into_iter().collect::<Vec<_>>()
    );
    Ok(())
}

#[test]
fn multiline_chat_shift_enter_inserts_and_enter_sends_once() {
    let mut app = Harness::default();
    app.assistant.active = Some((rengine_ai::provider::Provider::Ollama, "test-model".into()));
    app.frame(vec![]);
    app.click(pos2(325., 612.));
    let enter = |modifiers| Event::Key {
        key: egui::Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    };
    app.frame(vec![
        Event::Text("ilk satır".into()),
        enter(Modifiers::SHIFT),
    ]);
    assert!(app.panels.take_request().is_none());
    assert_eq!(app.panels.draft, "ilk satır\n");
    app.frame(vec![Event::Text("ikinci satır".into())]);
    app.frame(vec![enter(Modifiers::NONE)]);
    assert!(
        matches!(app.panels.take_request(),Some(crate::Request::Ask(text,ctx)) if text=="ilk satır\nikinci satır" && ctx.scene && ctx.selection)
    );
    assert!(app.panels.draft.is_empty());
    assert!(app.panels.take_request().is_none());
}

#[test]
fn resize_and_fold_chat_preserve_draft_and_viewport() {
    let mut app = Harness::default();
    app.panels.draft = "keep me".into();
    let original = app.frame(vec![]).viewport.rect;
    let grip = original.center_bottom() + vec2(0., 4.);
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    app.frame(vec![Event::PointerMoved(grip), button(grip, true)]);
    let target = grip - vec2(0., 110.);
    app.frame(vec![Event::PointerMoved(target)]);
    let resized = app.frame(vec![button(target, false)]).viewport.rect;
    assert!(resized.height() < original.height() - 90.);
    app.click(resized.left_bottom() + vec2(36., 22.));
    let folded = app.frame(vec![]).viewport.rect;
    assert!(folded.height() > original.height());
    app.click(folded.left_bottom() + vec2(36., 22.));
    assert_eq!(app.frame(vec![]).viewport.rect, resized);
    assert_eq!(app.panels.draft, "keep me");
}

#[test]
fn settings_gear_shortcut_localized_ui_and_reset_are_interactive() {
    let mut app = Harness::default();
    app.frame(vec![]);
    app.click(pos2(991., 27.));
    assert!(matches!(
        app.panels.dialog,
        Some(crate::panels::Dialog::Settings)
    ));
    for _ in 0..15 {
        app.frame(vec![]);
    }
    app.target("Settings");
    app.press_label("Türkçe");
    app.press_label("Kanat · High contrast");
    app.press_label("Enable undo and redo shortcuts");
    for tab in [
        "Chat",
        "Context",
        "Skills & tools",
        "Project",
        "Accounts",
        "General",
    ] {
        app.press_label(tab);
        app.target("Save settings");
    }
    app.press_label("Save settings");
    let Some(crate::Request::SaveSettings(prefs)) = app.panels.take_request() else {
        unreachable!("save not emitted")
    };
    assert!(prefs.user.turkish && prefs.user.high_contrast && !prefs.user.shortcuts);
    app.assistant.settings = prefs;
    app.frame(vec![]);
    let key = |key| Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::COMMAND,
    };
    assert!(app.frame(vec![key(egui::Key::Z)]).actions.is_empty());
    app.frame(vec![key(egui::Key::Comma)]);
    app.target("Ayarlar");
    app.press_label("Varsayılana dön");
    app.press_label("Kullanıcı ayarları");
    app.press_label("Ayarları kaydet");
    assert!(
        matches!(app.panels.take_request(),Some(crate::Request::SaveSettings(p)) if p==crate::Settings::default())
    );
}

#[test]
fn model_popup_switches_provider_and_only_offers_supported_levels() {
    use rengine_ai::provider::{Provider, reasoning::Effort};
    let mut app = Harness::default();
    app.frame(vec![]);
    app.press_label("gpt-5.2");
    app.target("OpenAI");
    app.press_label("Anthropic");
    app.press_label("Use for this conversation");
    assert!(
        matches!(app.panels.take_request(),Some(crate::Request::SelectModel(Provider::Anthropic,m)) if m=="claude-sonnet-4-6")
    );
    app.press_label("Thinking  ·  Auto");
    let warning = app.target("Higher levels may take longer and use more quota.");
    assert!(warning.y < app.target("Thinking  ·  Auto").y);
    app.press_label("Ultra");
    assert!(matches!(
        app.panels.take_request(),
        Some(crate::Request::Effort(Effort::Ultra))
    ));
    app.assistant.settings.project.model = "gpt-5.4-mini".into();
    app.target("Level —");
    app.assistant.settings.user.allow_tools = false;
    app.target("Thinking  ·  Auto");
    app.assistant.settings.project.provider = Provider::Compatible;
    app.target("Level —");
    app.assistant.settings.project.provider = Provider::OpenAi;
    app.assistant.settings.project.model = "gpt-5.1".into();
    app.press_label("Thinking  ·  Auto");
    app.target("High");
    assert!(!app.labels.iter().any(|(label, _)| label == "Ultra"));
}

#[test]
fn composer_fits_turkish_and_english_at_minimum_and_full_widths() {
    use rengine_ai::provider::{Provider, reasoning::Effort};
    let mut app = Harness::default();
    app.assistant.settings.project.provider = Provider::Anthropic;
    app.assistant.settings.project.model = "claude-sonnet-4-6".into();
    app.assistant.settings.project.effort = Effort::Medium;
    for width in [900., 1024., 1360., 1460., 1562.] {
        app.size = Some(vec2(width, 540.));
        for turkish in [false, true] {
            app.assistant.settings.user.turkish = turkish;
            app.frame(vec![]);
            let viewport = app.frame(vec![]).viewport.rect;
            let rect = |text: &str| {
                app.labels
                    .iter()
                    .find(|(name, _)| name.contains(text))
                    .map(|(_, r)| *r)
            };
            let model = rect("claude-son").unwrap_or(Rect::NOTHING);
            let level = rect(if turkish { "Normal" } else { "Medium" }).unwrap_or(Rect::NOTHING);
            let connect = rect(if turkish { "Bağlan" } else { "Connect" }).unwrap_or(Rect::NOTHING);
            assert!(
                model.left() > viewport.left()
                    && level.left() > model.right()
                    && connect.left() > level.right()
                    && connect.right() < viewport.right()
                    && (model.center().y - level.center().y).abs() < 6.,
                "{width} {turkish} {viewport:?} {model:?} {level:?} {connect:?}"
            );
        }
    }
}

#[test]
fn the_bar_of_the_chat_keeps_its_buttons_apart_at_every_width()
-> Result<(), rengine_core::SceneError> {
    use rengine_core::{EntityUid, SceneEntity, SceneOp, Shape, Transform};
    let mut app = Harness::default();
    app.scene.edit(&[SceneOp::SpawnEntity {
        entity: EntityUid::generate(),
        data: SceneEntity {
            components: Default::default(),
            gameplay: None,
            name: "Camp / A log bench with a very long name".into(),
            shape: Shape::Cube,
            transform: Transform {
                translation: [0.; 3],
                rotation: [0., 0., 0., 1.],
                scale: [1.; 3],
            },
            color: [0.5; 3],
        },
    }])?;
    app.panels.drafts = vec!["Later".into(); 12];
    for width in [900., 960., 1024., 1100., 1200., 1290., 1372.] {
        app.size = Some(vec2(width, 700.));
        for turkish in [false, true] {
            app.assistant.settings.user.turkish = turkish;
            app.frame(vec![]);
            let scene = app.frame(vec![]).viewport.rect;
            let bar = Rect::from_min_size(scene.left_bottom(), vec2(scene.width(), 40.));
            let mut texts: Vec<_> = app
                .labels
                .iter()
                .filter(|(_, r)| bar.intersects(*r))
                .collect();
            texts.sort_by(|a, b| a.1.left().total_cmp(&b.1.left()));
            for pair in texts.windows(2) {
                let gap = pair[1].1.left() - pair[0].1.right();
                assert!(gap >= 9., "{width} {turkish} {pair:?}");
            }
            let last = texts
                .last()
                .map(|(text, r)| (text.as_str(), r.right() < bar.right() - 8.));
            assert_eq!(
                last,
                Some((if turkish { "Geçmiş" } else { "History" }, true))
            );
            let skills = if turkish { "Beceriler" } else { "Skills" };
            assert!(texts.iter().any(|(text, _)| text == skills), "{width}");
        }
    }
    // The drafts stay in reach where the bar has no room for them.
    app.size = Some(vec2(900., 700.));
    app.assistant.settings.user.turkish = false;
    app.press_label("History");
    app.press_label("Drafts (12)");
    app.press_label("Open drafts…");
    assert!(matches!(
        app.panels.dialog,
        Some(crate::panels::Dialog::Drafts)
    ));
    Ok(())
}

#[test]
fn a_narrow_scene_keeps_the_tools_below_the_view() {
    let mut app = Harness::default();
    for (width, below) in [(900., true), (960., true), (1200., false)] {
        app.size = Some(vec2(width, 540.));
        for turkish in [false, true] {
            app.assistant.settings.user.turkish = turkish;
            app.frame(vec![]);
            let scene = app.frame(vec![]).viewport.rect;
            let view = app.target(if turkish { "Uçuş" } else { "Fly" });
            let names = if turkish {
                ["Taşı", "Döndür", "Ölçek", "Dünya", "0.25"]
            } else {
                ["Move", "Rotate", "Scale", "World", "0.25"]
            };
            for name in names {
                let place = app.target(name);
                assert!(scene.shrink(20.).contains(place), "{name} {width}");
                assert_eq!(place.y > view.y + 25., below, "{name} {width}");
            }
        }
    }
    app.playing = true;
    app.size = Some(vec2(900., 540.));
    app.frame(vec![]);
    app.frame(vec![]);
    assert!(!app.labels.iter().any(|(text, _)| text == "Döndür"));
}

#[test]
fn codex_quota_windows_stack_on_narrow_screens_and_keep_remaining_visible() {
    use rengine_ai::provider::{
        Provider,
        profiles::{Profile, Window, now},
    };
    for width in [360., 390., 480., 900., 1360.] {
        let mut app = Harness {
            size: Some(vec2(width, 768.)),
            ..Default::default()
        };
        app.assistant.settings.user.turkish = true;
        app.assistant.settings.user.high_contrast = width == 480.;
        let mut row = Profile::new("ChatGPT 1".into(), Provider::Codex, "test-model".into());
        row.state = "Quota".into();
        for (duration, left) in [("5h", 0.), ("7d", 21.)] {
            row.report.windows.push(Window {
                label: format!("Codex · {duration} (%)"),
                used: Some(100. - left),
                remaining: Some(left),
                reset: Some(now() + 3700),
                budget: true,
            });
        }
        app.assistant.accounts.rows.push(row);
        app.panels.ai.usage_tab(&app.ctx);
        app.panels.dialog = Some(crate::panels::Dialog::Account);
        app.target("Kota dolu");
        let first = app.target("5 saatlik kota");
        let second = app.target("7 günlük kota");
        if width >= 900. {
            assert!((second.y - first.y).abs() < 1. && second.x > first.x);
        } else {
            assert!(second.y > first.y && (first.x - second.x).abs() < 20.);
        }
        let empty = app.target("Kalan %0");
        let remaining = app.target("Kalan %21");
        assert!((empty.y - first.y).abs() < 2.);
        assert!((remaining.y - second.y).abs() < 2.);
        app.target("Test et ve yenile");
        assert!(
            !app.labels
                .iter()
                .any(|(s, _)| s.contains("Sağlayıcı bildirmiyor"))
        );
        assert!(app.panels.take_request().is_none());
    }
}

#[test]
fn long_profile_names_and_feedback_fit_in_a_narrow_dialog() {
    use rengine_ai::provider::{Provider, profiles::Profile};
    let mut app = Harness {
        size: Some(vec2(360., 640.)),
        ..Default::default()
    };
    let mut row = Profile::new("W".repeat(40), Provider::OpenAi, "model".repeat(30));
    row.state = "Access denied".into();
    app.assistant.accounts.active = Some(row.id);
    app.assistant.accounts.rows.push(row);
    app.assistant.account_feedback = true;
    app.assistant.error = true;
    app.assistant.message =
        "Unable to refresh the model catalog. Check the connection and try again.".into();
    app.panels.ai.usage_tab(&app.ctx);
    app.panels.dialog = Some(crate::panels::Dialog::Account);
    app.target("Access denied");
    app.target("Active");
    app.target(&app.assistant.message.clone());
    for (text, rect) in &app.labels {
        if text == "Access denied" || text.starts_with("WWW") || text == &app.assistant.message {
            assert!(
                rect.left() >= 0. && rect.right() <= 360.,
                "{text}: {rect:?}"
            );
        }
    }
    app.press_label("Test & refresh");
    assert!(matches!(
        app.panels.take_request(),
        Some(crate::Request::Profiles(crate::accounts::Command::Refresh(
            _
        )))
    ));
}

#[test]
fn held_messages_still_require_an_explicit_action() {
    use crate::accounts::{Command, Hold};
    let mut app = Harness::default();
    app.assistant.accounts.hold = Some(Hold {
        id: uuid::Uuid::new_v4(),
        source: uuid::Uuid::new_v4(),
        model: "test-model".into(),
        index: 0,
        checkpoint: Vec::new(),
        attachments: Default::default(),
        reset: None,
        armed: false,
        checked: false,
        throttle: false,
    });
    app.panels.ai.usage_tab(&app.ctx);
    app.panels.dialog = Some(crate::panels::Dialog::Account);
    app.target("Pending message");
    app.press_label("Review & resume");
    assert!(app.panels.take_request().is_none());
    app.press_label("Dismiss wait");
    assert!(matches!(
        app.panels.take_request(),
        Some(crate::Request::Profiles(Command::Dismiss))
    ));
}

#[test]
fn editing_exposes_move_commands_for_the_correct_profile() {
    use rengine_ai::provider::{Provider, profiles::Profile};
    let mut app = Harness {
        size: Some(vec2(1200., 900.)),
        ..Default::default()
    };
    for name in ["First", "Second"] {
        app.assistant.accounts.rows.push(Profile::new(
            name.into(),
            Provider::OpenAi,
            "model".into(),
        ));
    }
    let id = app.assistant.accounts.rows[1].id;
    app.panels.ai.usage_tab(&app.ctx);
    app.panels.dialog = Some(crate::panels::Dialog::Account);
    app.press_label("Edit");
    assert!(app.panels.take_request().is_none());
    app.press_label("Move up");
    assert!(
        matches!(app.panels.take_request(), Some(crate::Request::Profiles(crate::accounts::Command::Move(slot,true))) if slot == id)
    );
}

#[test]
fn account_navigation_does_not_connect_or_switch_on_its_own() {
    let mut app = Harness::default();
    app.panels.ai.usage_tab(&app.ctx);
    app.panels.dialog = Some(crate::panels::Dialog::Account);
    for (tab, content) in [
        ("Add profile", "API key"),
        ("Meshy", "Connect Meshy"),
        ("Blender", "Check installation"),
        ("Usage & accounts", "Sign in with ChatGPT"),
    ] {
        app.press_label(tab);
        app.target(content);
        assert!(app.panels.take_request().is_none());
    }
}

#[test]
fn usage_panel_selects_a_profile_keeps_draft_and_labels_unknown_quota() {
    use crate::accounts::Command;
    use rengine_ai::provider::{Provider, profiles::Profile};
    let mut app = Harness {
        size: Some(vec2(1360., 680.)),
        ..Default::default()
    };
    app.panels.draft = "keep this draft".into();
    let row = Profile::new(
        "Studio".into(),
        Provider::OpenAi,
        Provider::OpenAi.default_model().into(),
    );
    let id = row.id;
    app.assistant.accounts.rows.push(row);
    app.assistant.settings.user.turkish = true;
    app.frame(vec![]);
    app.press_label("Hesaplar · Kullanım");
    app.target("Kullanım ve hesaplar");
    app.target("Kalan kota    Sağlayıcı bildirmiyor");
    app.target("Yenilenme    Sağlayıcı bildirmiyor");
    assert!(
        !app.labels
            .iter()
            .any(|(s, _)| s == "API anahtarı" || s == "Use reset" || s == "API key")
    );
    app.press_label("Seç");
    assert!(
        matches!(app.panels.take_request(),Some(crate::Request::Profiles(Command::Select(p))) if p==id)
    );
    assert_eq!(app.panels.draft, "keep this draft");
}

#[test]
fn usage_displays_provider_budget_and_request_separately_and_emits_refresh() {
    use rengine_ai::provider::{
        Provider,
        profiles::{Profile, Window, now},
    };
    let mut app = Harness {
        size: Some(vec2(1360., 680.)),
        ..Default::default()
    };
    let mut row = Profile::new(
        "Studio".into(),
        Provider::OpenRouter,
        Provider::OpenRouter.default_model().into(),
    );
    let id = row.id;
    row.report.updated = now();
    row.report.tokens = Some(218);
    row.report.windows.push(Window {
        label: "Budget · weekly USD".into(),
        used: Some(3.),
        remaining: Some(7.),
        reset: Some(now() + 3600),
        budget: true,
    });
    app.assistant.accounts.rows.push(row);
    app.assistant.accounts.active = Some(id);
    app.frame(vec![]);
    app.press_label("Studio · Usage");
    for label in [
        "Active",
        "Budget · weekly USD",
        "Used 3",
        "Left 7",
        "Last request · tokens   218",
    ] {
        app.target(label);
    }
    assert!(
        app.labels
            .iter()
            .any(|(s, _)| s.starts_with("Reset    ") && s.contains(" · "))
    );
    app.press_label("Test & refresh");
    assert!(
        matches!(app.panels.take_request(),Some(crate::Request::Profiles(crate::accounts::Command::Refresh(p))) if p==id)
    );
}

#[test]
fn browser_login_is_explicit_and_distinct_from_cloud_api_keys() {
    use crate::accounts::Command;
    use rengine_ai::provider::Provider;
    for (label, provider) in [
        ("Sign in with ChatGPT", Provider::Codex),
        ("Sign in with OpenRouter", Provider::OpenRouter),
    ] {
        let mut app = Harness {
            size: Some(vec2(1360., 680.)),
            ..Default::default()
        };
        app.frame(vec![]);
        app.press_label("Accounts · Usage");
        app.target(label);
        assert!(app.panels.take_request().is_none());
        app.press_label(label);
        assert!(
            matches!(app.panels.take_request(),Some(crate::Request::Profiles(Command::Login(p,name))) if p==provider && !name.is_empty())
        );
    }
    let mut app = Harness {
        size: Some(vec2(1360., 680.)),
        ..Default::default()
    };
    app.frame(vec![]);
    app.press_label("Accounts · Usage");
    app.press_label("Claude · API key");
    app.target("Anthropic");
    app.target("Load models");
    app.target("API key");
    assert!(app.panels.take_request().is_none());
}

#[test]
fn account_models_in_chat_are_not_hardcoded_or_shared() {
    use rengine_ai::provider::{Provider, profiles::Profile};
    let mut app = Harness::default();
    for (name, model) in [("Other", "not-yours"), ("Studio", "fixture-future-chat")] {
        let row = Profile::new(name.into(), Provider::OpenAi, "gpt-5.2".into());
        app.assistant.accounts.active = Some(row.id);
        app.assistant
            .accounts
            .catalogs
            .entry(row.id)
            .or_default()
            .ids = vec![model.into()];
        app.assistant.accounts.rows.push(row);
    }
    app.frame(vec![]);
    app.press_label("gpt-5.2");
    app.target("fixture-future-chat");
    assert!(
        !app.labels
            .iter()
            .any(|(s, _)| s == "not-yours" || s == "gpt-5.4-mini")
    );
    app.press_label("fixture-future-chat");
    app.press_label("Use for this conversation");
    assert!(
        matches!(app.panels.take_request(),Some(crate::Request::SelectModel(Provider::OpenAi,m)) if m=="fixture-future-chat")
    );
}

#[test]
fn settings_can_adopt_the_active_chatgpt_profile_and_new_models() {
    use rengine_ai::provider::{Provider, profiles::Profile};
    let mut app = Harness::default();
    let row = Profile::new("Home".into(), Provider::Codex, "profile-default".into());
    app.assistant.active = Some((row.provider, row.model.clone()));
    app.assistant.accounts.active = Some(row.id);
    app.assistant
        .accounts
        .catalogs
        .entry(row.id)
        .or_default()
        .ids = vec!["profile-default".into(), "new-codex-model".into()];
    app.assistant.accounts.rows.push(row);
    app.frame(vec![]);
    app.click(pos2(991., 27.));
    for _ in 0..15 {
        app.frame(vec![]);
    }
    app.press_label("Chat");
    app.press_label("Use active model · ChatGPT (Codex) / profile-default");
    app.press_label("new-codex-model");
    app.press_label("Save settings");
    assert!(
        matches!(app.panels.take_request(),Some(crate::Request::SaveSettings(p)) if p.project.provider==Provider::Codex && p.project.model=="new-codex-model")
    );
}

#[test]
fn welcome_and_settings_use_the_same_connection_forms() {
    for welcome in [true, false] {
        for skill in [false, true] {
            let mut app = Harness::turkish();
            if welcome {
                app.home.screen = crate::hub::Screen::Welcome;
                app.target("Parkurla başla");
            } else {
                app.frame(vec![]);
                app.click(pos2(991., 27.));
                for _ in 0..15 {
                    app.frame(vec![]);
                }
                app.press_label("Hesaplar");
            }
            if skill {
                app.press_label("Meshy’yi bağla");
                app.target("Meshy’ye bağlan");
                app.target("Bağlantıyı kes");
            } else {
                app.press_label("AI hesabı bağla");
                app.target("ChatGPT ile giriş yap");
                app.target("Claude · API anahtarı");
            }
            assert!(app.panels.take_request().is_none());
        }
    }
}

#[test]
fn welcome_retry_only_reopens_the_form_and_start_is_local() {
    let mut app = Harness::turkish();
    app.home.screen = crate::hub::Screen::Welcome;
    app.assistant.error = true;
    app.assistant.account_feedback = true;
    app.assistant.message = "Offline".into();
    app.press_label("Yeniden dene…");
    assert!(matches!(
        app.panels.dialog,
        Some(crate::panels::Dialog::Account)
    ));
    assert!(app.panels.take_request().is_none());
    app.panels.dialog = None;
    for _ in 0..15 {
        app.frame(vec![]);
    }
    app.press_label("Parkurla başla");
    assert!(matches!(
        app.panels.take_project_command(),
        Some(crate::hub::Command::Continue)
    ));
    assert!(app.panels.take_request().is_none());
}

#[test]
fn guide_keeps_instructions_and_connections_visible() {
    for ((width, height), turkish) in [
        (900., 540.),
        (1298., 563.),
        (900., 700.),
        (1560., 700.),
        (1280., 720.),
        (1360., 800.),
        (1920., 1080.),
    ]
    .into_iter()
    .flat_map(|size| [(size, false), (size, true)])
    {
        let mut app = Harness {
            size: Some(vec2(width, height)),
            ..Default::default()
        };
        app.assistant.settings.user.turkish = turkish;
        app.home.screen = crate::hub::Screen::Welcome;
        app.assistant.settings.user.high_contrast = width == 900.;
        app.frame(vec![]);
        app.frame(vec![]);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(width, height));
        for (label, rect) in &app.labels {
            assert!(
                screen.contains_rect(*rect),
                "{label} at {rect:?} outside {screen:?}"
            );
        }
        for (english, local) in [
            ("Welcome to REngine", "REngine’e hoş geldiniz"),
            ("Start with a course", "Parkurla başla"),
            ("First steps", "İlk adımlar"),
            ("Save and continue", "Kaydedin ve devam edin"),
            ("Connect AI account", "AI hesabı bağla"),
            ("Connect Meshy", "Meshy’yi bağla"),
        ] {
            let label = if turkish { local } else { english };
            assert!(
                app.labels.iter().any(|(name, _)| name == label),
                "missing {label}"
            );
        }
    }
}

#[test]
fn guide_routes_once_and_can_be_revisited_without_losing_the_draft() {
    use crate::hub::{Command, Screen, Template};
    let mut app = Harness::turkish();
    app.home.screen = Screen::Welcome;
    app.home.parent = "Projeler".into();
    app.press_label("Proje aç");
    assert!(matches!(
        app.panels.take_project_command(),
        Some(Command::Continue)
    ));
    app.home.screen = Screen::Center;
    app.target("Projeyi aç");
    app.press_label("Yeni proje");
    app.press_label("2");
    app.press_label("Pine Ridge");
    app.press_label("Başlangıç");
    app.press_label("Parkurla başla");
    assert!(app.panels.take_project_command().is_none());
    app.press_label("Proje oluştur");
    assert!(matches!(
        app.panels.take_project_command(),
        Some(Command::Create(_, _, Template::Course, 2))
    ));
    assert!(app.panels.take_request().is_none());
}

#[test]
fn welcome_waits_for_pending_work() {
    let mut app = Harness::turkish();
    app.home.screen = crate::hub::Screen::Welcome;
    app.assistant.busy = true;
    for label in [
        "Parkurla başla",
        "Proje aç",
        "AI hesabı bağla",
        "Meshy’yi bağla",
    ] {
        app.press_label(label);
        assert!(app.panels.take_project_command().is_none());
        assert!(app.panels.dialog.is_none());
    }
}

#[test]
fn guide_names_the_actual_editor_controls() {
    let mut app = Harness::default();
    app.home.screen = crate::hub::Screen::Welcome;
    app.assistant.settings.user.shortcuts = false;
    for (turkish, play, save) in [(true, "“Oynat”", "“Kaydet”"), (false, "“Play”", "“Save”")]
    {
        app.assistant.settings.user.turkish = turkish;
        app.frame(vec![]);
        app.frame(vec![]);
        let contains = |text: &str| app.labels.iter().any(|(label, _)| label.contains(text));
        assert!(contains(play) && contains(save) && !contains("Ctrl+S"));
    }
}

#[test]
fn save_prompt_keeps_cancel_and_discard_separate() {
    use crate::hub::{Command, Screen};
    let mut app = Harness::turkish();
    app.home.screen = Screen::Confirm;
    app.press_label("İptal");
    assert!(matches!(
        app.panels.take_project_command(),
        Some(Command::Cancel)
    ));
    app.press_label("Kaydet");
    assert!(matches!(
        app.panels.take_project_command(),
        Some(Command::Leave(true))
    ));
    app.press_label("Kaydetmeden çık");
    assert!(matches!(
        app.panels.take_project_command(),
        Some(Command::Leave(false))
    ));
}

#[test]
fn project_center_keeps_creation_controls_in_view() {
    use crate::hub::{Command, Screen, Template};
    for ((width, height), turkish) in [
        (900., 540.),
        (1298., 563.),
        (1560., 700.),
        (1360., 800.),
        (1920., 1080.),
    ]
    .into_iter()
    .flat_map(|size| [(size, false), (size, true)])
    {
        let mut app = Harness {
            size: Some(vec2(width, height)),
            ..Default::default()
        };
        app.assistant.settings.user.turkish = turkish;
        app.home.screen = Screen::Center;
        app.home.parent = "Projeler".into();
        app.assistant.settings.user.high_contrast = width == 900.;
        app.frame(vec![]);
        app.frame(vec![]);
        for (english, local) in [
            ("Empty project", "Boş proje"),
            ("Collect and finish", "Topla ve bitir"),
            ("Pine Ridge", "Pine Ridge"),
            ("Coins at the start", "Başlangıç altını"),
            ("Location", "Konum"),
            ("Browse", "Göz at"),
            ("Create project", "Proje oluştur"),
            ("English", "Türkçe"),
        ] {
            let title = if turkish { local } else { english };
            assert!(
                app.labels.iter().any(|(name, r)| name == title
                    && r.left() >= 0.
                    && r.top() >= 0.
                    && r.right() <= width
                    && r.bottom() <= height),
                "{title} outside {width} x {height}"
            );
        }
        if width == 900. {
            app.press_label("2");
            app.press_label(if turkish {
                "Proje oluştur"
            } else {
                "Create project"
            });
            let first = if turkish {
                "İlk Oyunum 1"
            } else {
                "My First Game 1"
            };
            assert!(matches!(app.panels.take_project_command(),
                Some(Command::Create(name, folder, Template::Course, 2))
                if name == first && folder == app.home.parent));
        }
    }
}

#[test]
fn language_switch_reads_in_its_own_language_and_changes_nothing_else() {
    use crate::hub::Screen;
    for screen in [Screen::Welcome, Screen::Center] {
        let mut app = Harness::turkish();
        app.home.screen = screen;
        app.press_label("Türkçe");
        assert!(app.panels.take_request().is_none());
        app.press_label("English");
        assert!(matches!(
            app.panels.take_request(),
            Some(crate::Request::Language(false))
        ));
        assert!(app.panels.take_project_command().is_none());
        app.assistant.settings.user.turkish = false;
        app.target("Project Center");
        app.press_label("Türkçe");
        assert!(matches!(
            app.panels.take_request(),
            Some(crate::Request::Language(true))
        ));
    }
}

#[test]
fn the_proposed_name_follows_the_language_until_somebody_writes_one() {
    use crate::hub::Screen;
    let mut app = Harness::turkish();
    app.home.screen = Screen::Center;
    app.press_label("Yeni proje");
    app.target("İlk Oyunum 1");
    app.assistant.settings.user.turkish = false;
    app.press_label("My First Game 1");
    app.frame(vec![Event::Key {
        key: egui::Key::A,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::COMMAND,
    }]);
    app.frame(vec![Event::Text("Adam".into())]);
    app.assistant.settings.user.turkish = true;
    app.target("Adam");
}

#[test]
fn project_center_search_relocation_and_template_shortcuts() {
    use crate::hub::{Command, Recent, Screen, Template};
    let mut app = Harness::turkish();
    app.home.screen = Screen::Center;
    app.home.parent = "Projeler".into();
    let id = uuid::Uuid::new_v4();
    app.home.recent = vec![
        Recent {
            id,
            name: "İlk Oyunum 1".into(),
            folder: "eski".into(),
            opened: 0,
            missing: true,
        },
        Recent {
            id: uuid::Uuid::new_v4(),
            name: "Orman".into(),
            folder: "yeni".into(),
            opened: 1,
            missing: false,
        },
    ];
    app.press_label("Proje adı veya konum ara");
    app.frame(vec![Event::Text("ilk".into())]);
    app.target("İlk Oyunum 1");
    assert!(!app.labels.iter().any(|(name, _)| name == "Orman"));
    app.frame(vec![Event::Key {
        key: egui::Key::A,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::COMMAND,
    }]);
    app.frame(vec![Event::Key {
        key: egui::Key::Backspace,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    }]);
    app.press_label("Klasörü bul");
    app.press_label("Projeyi aç");
    assert!(matches!(app.panels.take_project_command(),
        Some(Command::Open(path,Some(key))) if key == id && path == std::path::Path::new("eski")));
    app.press_label("Projelerim");
    app.press_label("Pine Ridge");
    app.press_label("Proje oluştur");
    assert!(matches!(app.panels.take_project_command(),
        Some(Command::Create(name, folder, Template::Pine, _))
        if name == "İlk Oyunum 2" && folder == app.home.parent));
}

#[test]
fn compact_preferences_keep_actions_visible_and_discard_cancelled_edits() {
    for size in [vec2(640., 460.), vec2(390., 540.)] {
        let mut app = Harness {
            size: Some(size),
            ..Default::default()
        };
        app.panels.open_settings(&app.assistant);
        for _ in 0..10 {
            app.frame(vec![]);
        }
        app.press_label("Türkçe");
        for label in ["Save settings", "Cancel", "Reset defaults"] {
            let point = app.target(label);
            assert!(point.x < size.x && point.y < size.y);
        }
        app.press_label("Cancel");
        assert!(app.panels.dialog.is_none());
        assert!(app.panels.take_request().is_none());
        app.panels.open_settings(&app.assistant);
        app.press_label("Save settings");
        assert!(
            matches!(app.panels.take_request(),Some(crate::Request::SaveSettings(settings)) if settings==app.assistant.settings)
        );
    }
}

#[test]
fn compact_preferences_explain_invalid_drafts_and_block_save() {
    let mut app = Harness {
        size: Some(vec2(520., 460.)),
        ..Default::default()
    };
    app.assistant.settings.project.model.clear();
    app.panels.open_settings(&app.assistant);
    for _ in 0..10 {
        app.frame(vec![]);
    }
    let error = app.target("Enter a valid model ID. Keep API keys in AI Account.");
    assert!(error.y < app.target("Save settings").y);
    app.press_label("Save settings");
    assert!(app.panels.take_request().is_none());
    assert!(matches!(
        app.panels.dialog,
        Some(crate::panels::Dialog::Settings)
    ));
}

#[test]
fn a_new_scene_gets_its_name_in_the_menu() {
    use rengine_core::SceneCommand;
    for (field, choice, command) in [
        (
            "Yeni sahne adı",
            "Bu sahneyi şablon olarak kullan",
            SceneCommand::Copy("Bölüm 2".into()),
        ),
        (
            "Yeni sahne adı",
            "Boş sahne oluştur",
            SceneCommand::New("Bölüm 2".into()),
        ),
    ] {
        let mut app = Harness::turkish();
        let start = format!("★ {}", app.scene.startup_scene());
        app.press_label(&start);
        // The click into the field must not close the menu.
        app.press_label(field);
        app.frame(vec![Event::Text("Bölüm 2".into())]);
        let choice = app.target(choice);
        assert_eq!(app.click(choice).actions, [Action::Scene(command)]);
        app.frame(vec![]);
        app.frame(vec![]);
        assert!(
            !app.labels
                .iter()
                .any(|(label, _)| label == "Boş sahne oluştur")
        );
    }
}
