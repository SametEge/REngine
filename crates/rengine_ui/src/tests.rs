//! Exercise real egui hit testing without a display or GPU device.

use egui::{Context, Event, Modifiers, PointerButton, Pos2, RawInput, Rect, TextureId, pos2, vec2};
use rengine_core::{OpBatch, ProjectSnapshot};

use crate::{Action, PanelModel, PanelOutput, Panels};

#[derive(Default)]
struct Harness {
    ctx: Context,
    panels: Panels,
    scene: ProjectSnapshot,
    playing: bool,
    assistant: crate::AssistantView,
}

impl Harness {
    fn frame(&mut self, events: Vec<Event>) -> PanelOutput {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1024., 680.))),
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
        let _ = self.ctx.end_pass();
        output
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
    let undo = || Event::Key {
        key: egui::Key::Z,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::COMMAND,
    };
    app.frame(vec![]);
    assert_eq!(app.frame(vec![undo()]).actions, [Action::Undo]);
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
