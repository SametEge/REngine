//! Synthetic input enters the exact pass used by Frame::layout. No OS input.
use super::*;
use egui::{
    Context, Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect, TextureId, pos2, vec2,
};
use rengine_core::{EntityUid, ProjectSnapshot, Shape};
use std::path::Path;
mod export;
mod graphics;
mod guide;

mod bridge;

type Test<T = ()> = Result<T, Box<dyn std::error::Error>>;

mod skills;

struct App {
    e: EditorSession,
    panels: Panels,
    ctx: Context,
    draws: Vec<Instance>,
    /// Everything painted in the last frame, bottom first.
    shapes: Vec<egui::Shape>,
    labels: Vec<(String, Pos2)>,
    viewport: Rect,
    time: f64,
    cursor: egui::CursorIcon,
}
fn key(key: Key, pressed: bool) -> Event {
    Event::Key {
        key,
        pressed,
        physical_key: None,
        repeat: false,
        modifiers: Modifiers::NONE,
    }
}
fn mouse(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        pressed,
        button: PointerButton::Primary,
        modifiers: Modifiers::NONE,
    }
}
fn flatten(shape: egui::Shape, out: &mut Vec<egui::Shape>) {
    if let egui::Shape::Vec(shapes) = shape {
        for shape in shapes {
            flatten(shape, out);
        }
    } else {
        out.push(shape);
    }
}
impl App {
    fn new() -> Test<Self> {
        let mut app = Self {
            e: EditorSession::starter()?,
            panels: Panels::default(),
            ctx: Context::default(),
            draws: vec![],
            shapes: vec![],
            labels: vec![],
            viewport: Rect::NOTHING,
            time: 0.,
            cursor: egui::CursorIcon::Default,
        };
        app.settle();
        Ok(app)
    }
    fn frame(&mut self, mut raw: RawInput, native: Option<Pos2>) {
        raw.screen_rect = Some(Rect::from_min_size(Pos2::ZERO, vec2(1440., 920.)));
        self.time += 0.04;
        raw.time = Some(self.time);
        let (out, size) = editor_pass(
            &mut self.e,
            &mut self.panels,
            Duration::from_millis(40),
            &self.ctx,
            TextureId::User(1),
            (raw, native),
            &mut self.draws,
        );
        self.viewport = size;
        self.cursor = out.platform_output.cursor_icon;
        self.shapes.clear();
        for clipped in out.shapes {
            flatten(clipped.shape, &mut self.shapes);
        }
        self.labels = self
            .shapes
            .iter()
            .filter_map(|shape| {
                if let egui::Shape::Text(t) = shape {
                    Some((t.galley.text().trim().into(), t.pos + t.galley.size() * 0.5))
                } else {
                    None
                }
            })
            .collect();
    }
    /// Viewport symbols of objects without a shape, with their paint order.
    fn markers(&self) -> Vec<(usize, Pos2)> {
        let circle = |(n, shape): (usize, &egui::Shape)| match shape {
            egui::Shape::Circle(c) if c.radius == rengine_ui::MARKER => Some((n, c.center)),
            _ => None,
        };
        self.shapes.iter().enumerate().filter_map(circle).collect()
    }
    fn events(&mut self, events: Vec<Event>) {
        self.frame(
            RawInput {
                events,
                ..Default::default()
            },
            None,
        );
    }
    fn settle(&mut self) {
        for _ in 0..9 {
            self.events(vec![]);
        }
    }
    fn locate(&self, name: &str) -> Test<Pos2> {
        self.labels
            .iter()
            .find(|(text, _)| text == name)
            .map(|(_, p)| *p)
            .ok_or_else(|| format!("Missing {name}: {:?}", self.labels).into())
    }
    fn click(&mut self, p: Pos2) {
        self.events(vec![Event::PointerMoved(p), mouse(p, true)]);
        self.events(vec![mouse(p, false)]);
        self.settle();
    }
    fn screen(&self, point: [f32; 3]) -> Pos2 {
        let view = self.e.camera.view_projection(self.viewport.aspect_ratio());
        let p = view.project_point3(point.into());
        self.viewport.center()
            + vec2(p.x * self.viewport.width(), -p.y * self.viewport.height()) * 0.5
    }
    fn hover(&mut self, paths: &[&Path], point: Pos2) {
        let file = |path: &&Path| egui::HoveredFile {
            path: Some((*path).into()),
            ..Default::default()
        };
        let hovered_files = paths.iter().map(file).collect();
        self.frame(
            RawInput {
                hovered_files,
                ..Default::default()
            },
            Some(point),
        );
    }
    fn release(&mut self, paths: &[&Path], point: Pos2) {
        let file = |path: &&Path| egui::DroppedFile {
            path: Some((*path).into()),
            ..Default::default()
        };
        let dropped_files = paths.iter().map(file).collect();
        self.frame(
            RawInput {
                dropped_files,
                ..Default::default()
            },
            Some(point),
        );
    }
    fn file(&mut self, path: &Path, point: Pos2) -> Test {
        self.files(&[path], point)
    }
    fn files(&mut self, paths: &[&Path], point: Pos2) -> Test {
        let before = self.e.project.revision();
        self.hover(paths, point);
        assert_eq!(self.e.project.revision(), before);
        self.release(paths, point);
        for _ in 0..250 {
            self.events(vec![]);
            if !self.e.files.view.importing {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(4));
        }
        Err("import stalled".into())
    }
    fn drag(&mut self, from: Pos2, to: Pos2) {
        self.events(vec![Event::PointerMoved(from), mouse(from, true)]);
        self.events(vec![Event::PointerMoved(from + vec2(17., 0.))]);
        self.events(vec![Event::PointerMoved(to)]);

        self.events(vec![mouse(to, false)]);
        self.settle();
    }
    #[track_caller]
    fn inspector(&self, id: EntityUid, name: &str) {
        assert_eq!(
            self.e.visible_selection(),
            Some(id),
            "wanted {name}, got {:?} play {}",
            self.e
                .visible_selection()
                .map(|uid| &self.e.project.entities()[&uid].name),
            self.e.play.is_some()
        );
        assert!(
            self.labels
                .iter()
                .any(|(t, p)| t == name && p.x > self.viewport.right()),
            "{:?}",
            self.labels
        );
        assert_eq!(self.draws.iter().filter(|d| d.selected).count(), 1);
    }
}

#[test]
fn native_and_catalog_events_route_to_only_one_target() -> Test {
    let mut a = App::new()?;
    a.e.project = ProjectSnapshot::default();
    a.e.selected = None;
    a.settle();
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/Kristal.gltf");
    let center = a.viewport.center();
    let chat = a.viewport.center_bottom() + vec2(0., 60.);
    a.file(&file, pos2(90., 845.))?;
    let id = *a.e.project.resources().keys().next().ok_or("no file")?;
    assert!(a.e.project.entities().is_empty() && a.e.files.view.attachment.is_none());
    a.file(&file, center)?;
    assert_eq!(a.e.project.entities().len(), 1);
    let placed = a.e.selected.ok_or("no selection")?;
    assert!((a.e.project.entities()[&placed].transform.translation[1] - 1.).abs() < 0.01);
    a.file(&file, chat)?;
    assert_eq!(a.e.files.view.attachment, Some(id));
    assert!(!a.e.studio.active() && a.e.studio.view.chat.is_empty());
    a.e.action(Action::Attach(None))?;
    a.settle();

    a.drag(
        a.labels
            .iter()
            .find(|(name, p)| name == "Kristal.gltf" && p.y > 650. && p.x < 240.)
            .ok_or("library item")?
            .1,
        chat,
    );
    assert_eq!(a.e.files.view.attachment, Some(id));
    assert_eq!(a.e.project.entities().len(), 1);
    a.drag(
        a.labels
            .iter()
            .find(|(name, p)| name == "Kristal.gltf" && p.y > 650. && p.x < 240.)
            .ok_or("library item")?
            .1,
        center + vec2(150., 40.),
    );
    assert_eq!(a.e.project.entities().len(), 2);
    assert!(
        a.e.project
            .entities()
            .values()
            .all(|d| d.shape == Shape::Mesh(id))
    );
    a.e.action(Action::Undo)?;
    assert_eq!(a.e.project.entities().len(), 1);
    a.e.action(Action::Redo)?;
    assert_eq!(a.e.project.entities().len(), 2);
    Ok(())
}

#[test]
fn flame_tree_numeric_edit_and_viewport_in_both_modes() -> Test {
    let mut a = App::new()?;
    let flame = a.e.flames[2];
    let other = a.e.selected.ok_or("missing crate")?;
    a.click(a.locate("Fire")?);
    a.click(a.locate("Flame 3")?);
    a.inspector(flame, "Flame 3");
    let before = a.e.project.entities()[&flame].transform;
    let field = a
        .labels
        .iter()
        .find(|(t, p)| p.x > a.viewport.right() && t == &format!("{:.2}", before.translation[0]))
        .ok_or("position field")?
        .1;
    a.drag(field, field + vec2(15., 0.));
    assert_ne!(a.e.project.entities()[&flame].transform, before);
    a.e.action(Action::Undo)?;
    a.settle();
    let project = a.e.project.clone();
    for playing in [false, true] {
        if playing {
            a.e.action(Action::TogglePlay)?;
            a.settle();
        }
        let t = a.e.project.entities()[&other].transform;
        let clip =
            a.e.camera
                .view_projection(a.viewport.aspect_ratio())
                .project_point3(t.translation.into());

        let pt = a.viewport.center()
            + vec2(clip.x * a.viewport.width(), -clip.y * a.viewport.height()) * 0.5;
        a.click(pt);
        a.inspector(other, "Supply crate");
        a.click(a.locate("Flame 3")?);
        a.inspector(flame, "Flame 3");
    }
    a.locate("Stop Play to edit")?;
    a.e.action(Action::TogglePlay)?;
    a.settle();
    a.inspector(flame, "Flame 3");
    assert_eq!(project, a.e.project);
    Ok(())
}

#[test]
fn fly_mouse_motion_vertical_keys_escape_and_focus() -> Test {
    let mut a = App::new()?;
    a.e.action(Action::TogglePlay)?;
    a.settle();
    a.click(a.locate("Fly")?);
    assert!(a.e.camera.fly);
    let c = a.viewport.center();
    a.events(vec![Event::PointerMoved(c)]);
    let before = a.e.camera.eye();
    let view = a.e.camera.view_projection(1.);
    a.events(vec![Event::MouseMoved(vec2(20., -10.))]);
    assert_ne!(a.e.camera.view_projection(1.), view);
    assert!((a.e.camera.eye() - before).length() < 0.001);
    a.events(vec![key(Key::Space, true)]);
    let up = a.e.camera.eye();
    assert!((up - before - Vec3::Y * 0.2).length() < 0.001);
    a.frame(
        RawInput {
            events: vec![key(Key::Space, false)],
            modifiers: Modifiers::SHIFT,
            ..Default::default()
        },
        None,
    );
    assert!((a.e.camera.eye() - before).length() < 0.001);
    a.events(vec![key(Key::W, true), Event::PointerMoved(c)]);
    assert!((a.e.camera.eye() - before).length() > 0.15);
    a.events(vec![key(Key::W, false), key(Key::Escape, true)]);
    assert!(a.e.play.is_some() && !a.e.camera.fly);
    a.events(vec![key(Key::Escape, false)]);
    a.click(a.locate("Fly")?);
    a.click(a.locate("Fly")?);
    assert!(!a.e.camera.fly);
    a.click(a.locate("Fly")?);
    a.frame(
        RawInput {
            focused: false,
            ..Default::default()
        },
        None,
    );
    assert!(!a.e.camera.fly && a.e.play.is_some());
    a.e.action(Action::TogglePlay)?;
    a.settle();
    a.click(a.locate("Fly")?);
    let chat = pos2(a.viewport.center().x, 862.);
    a.click(chat);
    assert!(!a.e.camera.fly && !a.ctx.wants_keyboard_input());
    a.click(chat);
    assert!(a.ctx.wants_keyboard_input());
    let eye = a.e.camera.eye();
    a.events(vec![
        key(Key::W, true),
        Event::Text("w".into()),
        Event::PointerMoved(c),
    ]);
    assert_eq!(eye, a.e.camera.eye());
    Ok(())
}

#[test]
fn playing_object_picks_and_inspects_live_pose_then_restores() -> Test {
    let mut a = App::new()?;
    a.e.project = ProjectSnapshot::default();
    a.e.selected = None;
    a.e.action(Action::Spawn(Shape::Cube))?;
    let pawn = a.e.selected.ok_or("pawn")?;
    let initial = a.e.project.clone();
    a.e.action(Action::TogglePlay)?;
    a.settle();
    let projection = a.e.camera.view_projection(a.viewport.aspect_ratio());
    let view = a.viewport;
    let screen = |t: [f32; 3]| {
        let p = projection.project_point3(t.into());
        view.center() + vec2(p.x * view.width(), -p.y * view.height()) * 0.5
    };
    let old = screen(a.draws[0].transform.translation);
    for _ in 0..5 {
        a.e.advance(Duration::from_millis(200), Vec3::X)?;
    }
    a.settle();
    let moved = a.draws[0].transform.translation;
    let new = screen(moved);
    assert!(new.distance(old) > 40.);
    a.click(old);
    assert_eq!(a.e.selected, None);
    a.click(new);
    a.inspector(pawn, "Cube 01");
    assert!(
        a.labels
            .iter()
            .any(|(text, pos)| pos.x > view.right() && text == &format!("{:.2}", moved[0]))
    );
    a.e.action(Action::TogglePlay)?;
    assert_eq!(a.e.project, initial);
    assert_eq!(a.e.selected, Some(pawn));
    Ok(())
}

#[test]
fn large_import_keeps_editor_pass_responsive_and_rejects_over_limit() -> Test {
    use crate::library::Target;
    use std::{fs, time::Instant};
    let mut a = App::new()?;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("Large.gltf");
    let mut data = include_bytes!("../../tests/fixtures/Kristal.gltf").to_vec();
    data.resize(32 << 20, b' ');
    fs::write(&path, data)?;
    let start = Instant::now();
    a.e.begin_import(Some(path.clone()), Target::Files, None);
    let dispatch = start.elapsed();
    let mut durations = Vec::new();
    let mut progress = 0;
    let mut toggled = false;
    while start.elapsed() < Duration::from_secs(25) {
        let t = Instant::now();
        a.events(vec![]);
        durations.push(t.elapsed());
        if !a.e.files.view.importing {
            break;
        }
        if !toggled {
            a.click(a.locate("Fly")?);
            assert!(a.e.camera.fly);
            toggled = true;
        }
        progress = progress.max(a.e.files.view.progress);
        std::thread::sleep(Duration::from_millis(3));
    }
    durations.sort();
    eprintln!(
        "32 MiB glTF dispatch {dispatch:?}, elapsed {:?}, {} synthetic frames, p95 {:?}, max {:?}, read {}%",
        start.elapsed(),
        durations.len(),
        durations[durations.len() * 95 / 100],
        durations.last(),
        progress
    );
    assert!(
        toggled && !a.e.files.view.importing && !a.e.project.resources().is_empty(),
        "{:?}",
        a.e.message
    );
    let project = a.e.project.clone();
    fs::File::create(&path)?.set_len(65 << 20)?;
    a.e.begin_import(Some(path), Target::Files, None);
    for _ in 0..200 {
        a.events(vec![]);
        if !a.e.files.view.importing {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let notice = a.e.message.as_ref().ok_or("no explanation")?;
    assert!(notice.failed && notice.text.contains("64 MiB"));
    assert!(notice.text.contains("Large.gltf"), "{notice:?}");
    assert_eq!(project, a.e.project);
    Ok(())
}

#[test]
fn flight_does_not_steer_a_player_or_type_into_the_scene() -> Test {
    let mut a = App::new()?;
    a.e.project = crate::game::build(2, false)?;
    a.e.selected = None;
    a.e.action(Action::Scene(rengine_core::SceneCommand::AlternateKeys(
        true,
    )))?;
    a.e.action(Action::TogglePlay)?;
    a.settle();
    let before = a.e.round().ok_or("no game")?.position;
    a.click(a.locate("Fly")?);
    a.events(vec![
        Event::PointerMoved(a.viewport.center()),
        key(Key::W, true),
        key(Key::Space, true),
        key(Key::Z, true),
    ]);
    a.settle();
    assert_eq!(a.e.round().ok_or("no game")?.position, before);
    a.events(vec![
        key(Key::W, false),
        key(Key::Z, false),
        key(Key::Space, false),
        key(Key::Escape, true),
    ]);
    a.events(vec![key(Key::Escape, false), key(Key::Z, true)]);
    assert_ne!(a.e.round().ok_or("no game")?.position, before);
    Ok(())
}

#[test]
fn add_menu_right_click_and_inspector_keyboard_focus() -> Test {
    let mut a = App::new()?;
    a.e.project = ProjectSnapshot::default();
    a.e.selected = None;
    a.settle();
    a.click(pos2(a.viewport.left() - 27., a.viewport.top() + 24.));
    a.click(a.locate("Camera")?);
    let camera = a.e.selected.ok_or("camera")?;
    assert!(a.e.project.entities()[&camera].components.camera);
    let p = a
        .labels
        .iter()
        .find(|(text, p)| text == "Camera" && p.x < a.viewport.left())
        .ok_or("missing tree row")?
        .1;
    let secondary = |pressed| Event::PointerButton {
        pos: p,
        pressed,
        button: PointerButton::Secondary,
        modifiers: Modifiers::NONE,
    };
    a.events(vec![Event::PointerMoved(p), secondary(true)]);
    a.events(vec![secondary(false)]);
    a.settle();
    a.click(a.locate("Duplicate    Ctrl+D")?);
    assert_eq!(a.e.project.entities().len(), 2);
    a.click(a.locate("Fly")?);
    let field = a.locate("Search properties")?;
    a.click(field);
    assert!(!a.e.camera.fly && !a.ctx.wants_keyboard_input());
    a.click(field);
    assert!(a.ctx.wants_keyboard_input());
    let before = a.e.camera.eye();
    a.events(vec![
        key(Key::W, true),
        Event::Text("w".into()),
        Event::PointerMoved(a.viewport.center()),
    ]);
    assert_eq!(before, a.e.camera.eye());
    assert!(!a.e.camera.fly);
    Ok(())
}

#[test]
fn noclip_turns_both_ways_outside_the_viewport_in_edit_and_play() -> Test {
    let mut a = App::new()?;
    for playing in [false, true] {
        if playing {
            a.e.action(Action::TogglePlay)?;
            a.settle();
        }
        a.click(a.locate("Fly")?);
        let view = a.viewport;
        let eye = a.e.camera.eye();
        let ahead = a.e.camera.view.ground_direction(Vec3::NEG_Z);
        let right = a.e.camera.view.ground_direction(Vec3::X);
        for side in [-1., 1.] {
            let outside = view.center() + vec2(side * (view.width() * 0.5 + 80.), 0.);
            assert!(!view.contains(outside));
            a.events(vec![
                Event::PointerMoved(outside),
                Event::MouseMoved(vec2(side * 100., 0.)),
            ]);
            let turned = a.e.camera.view.ground_direction(Vec3::NEG_Z);
            assert!(turned.dot(right) * side > 0.3);
            assert_eq!(a.cursor, egui::CursorIcon::None);
            // The return turn has no absolute cursor position at all.
            a.events(vec![
                Event::PointerGone,
                Event::MouseMoved(vec2(-side * 100., 0.)),
            ]);
            assert!((a.e.camera.view.ground_direction(Vec3::NEG_Z) - ahead).length() < 0.001);
            assert!((a.e.camera.eye() - eye).length() < 0.001);
        }
        a.events(vec![key(Key::Escape, true)]);
        a.events(vec![key(Key::Escape, false)]);
        assert!(!a.e.camera.fly);
        assert_eq!(a.e.play.is_some(), playing);
    }
    Ok(())
}

#[test]
fn noclip_uses_relative_motion_even_with_pointer_gone_and_exits_cleanly() -> Test {
    let mut a = App::new()?;
    let original = a.e.project.clone();
    a.click(a.locate("Fly")?);
    assert_eq!(a.cursor, egui::CursorIcon::None);
    let eye = a.e.camera.eye();
    let start = a.e.camera.view_projection(1.);
    a.events(vec![Event::PointerMoved(Pos2::ZERO)]);
    assert_eq!(start, a.e.camera.view_projection(1.));
    for _ in 0..24 {
        let prev = a.e.camera.view_projection(1.);
        a.events(vec![
            Event::MouseMoved(vec2(110., 0.)),
            Event::MouseMoved(vec2(90., 0.)),
        ]);
        assert_ne!(prev, a.e.camera.view_projection(1.));
        assert_eq!(a.cursor, egui::CursorIcon::None);
        assert!((a.e.camera.eye() - eye).length() < 0.001);
    }
    let view = a.e.camera.view_projection(1.);
    a.events(vec![]);
    assert_eq!(view, a.e.camera.view_projection(1.));
    a.events(vec![
        Event::MouseMoved(vec2(45., -6.)),
        key(Key::W, true),
        key(Key::D, true),
        key(Key::Space, true),
    ]);
    assert_ne!(view, a.e.camera.view_projection(1.));
    assert!(((a.e.camera.eye() - eye).length() - 0.2).abs() < 0.001);
    a.events(vec![
        key(Key::W, false),
        key(Key::D, false),
        key(Key::Space, false),
        key(Key::Escape, true),
    ]);
    assert_ne!(a.cursor, egui::CursorIcon::None);
    assert!(!a.e.camera.fly);
    let stop = a.e.camera.view_projection(1.);
    a.events(vec![
        key(Key::Escape, false),
        Event::MouseMoved(vec2(300., 300.)),
    ]);
    assert_eq!(stop, a.e.camera.view_projection(1.));
    assert_eq!(original, a.e.project);
    Ok(())
}

#[test]
fn offline_project_drop_play_reimport_reopen_and_chat_acceptance() -> Test {
    use rengine_ui::hub::{Command, Screen, Template};
    let dir = tempfile::tempdir()?;
    let app = || -> Test<App> {
        let mut a = App::new()?;
        a.e.studio.character_dir = Some(dir.path().join("characters"));
        a.e.studio.start()?;
        a.e.start_projects();
        a.settle();
        Ok(a)
    };
    let mut a = app()?;
    assert!(a.e.files.view.screen == Screen::Welcome);
    a.click(a.locate("Parkurla başla")?);
    assert!(a.e.files.view.screen == Screen::Center);
    a.e.project_command(
        Command::Create("Noclip".into(), dir.path().into(), Template::Empty, 0),
        &mut a.panels,
    );
    a.settle();
    assert!(a.e.files.view.screen == Screen::Editor);
    let file = dir.path().join("Kristal.gltf");
    let demo = include_str!("../../tests/fixtures/Kristal.gltf");
    std::fs::write(&file, demo)?;
    a.file(&file, pos2(90., 845.))?;
    assert!(a.e.project.entities().is_empty());
    let id = *a.e.project.resources().keys().next().ok_or("catalog")?;
    let old_source = a.e.project.resources()[&id].source;
    a.file(&file, a.viewport.center())?;
    let first = a.e.selected.ok_or("instance")?;
    let tile = a
        .labels
        .iter()
        .find(|(name, p)| name == "Kristal.gltf" && p.y > 650. && p.x < 240.)
        .ok_or("tile")?
        .1;
    a.drag(tile, a.viewport.center() + vec2(137., 65.));
    assert_eq!(a.e.project.entities().len(), 2);
    let mut item = a.e.project.entities()[&first].clone();
    item.components.collider = true;
    item.transform.scale = [0.7; 3];
    a.e.action(Action::Edit(first, item.clone()))?;
    for kind in ["Işık", "Kamera", "HUD"] {
        // Personal settings start in Turkish on a new computer.
        a.click(pos2(a.viewport.left() - 27., a.viewport.top() + 24.));
        a.click(a.locate(kind)?);
    }
    let scene = a.e.project.clone();
    a.e.action(Action::TogglePlay)?;
    a.settle();
    assert!(
        a.labels
            .iter()
            .any(|(s, p)| s == "HUD" && a.viewport.contains(*p))
    );
    let fly = a.locate("Fly").or_else(|_| a.locate("Uçuş"))?;
    a.click(fly);
    a.events(vec![Event::MouseMoved(vec2(103., -70.)), key(Key::W, true)]);
    assert_eq!(a.cursor, egui::CursorIcon::None);
    a.events(vec![key(Key::W, false), key(Key::Escape, true)]);
    assert!(a.e.play.is_some() && !a.e.camera.fly);
    a.events(vec![key(Key::Escape, false)]);
    a.e.action(Action::TogglePlay)?;
    assert_eq!(a.e.project, scene);
    std::fs::write(&file, format!("{demo} "))?;
    a.e.begin_import(Some(file.clone()), crate::library::Target::Files, Some(id));
    for _ in 0..250 {
        a.events(vec![]);
        if !a.e.files.view.importing {
            break;
        }
        std::thread::sleep(Duration::from_millis(4));
    }
    assert_ne!(a.e.project.resources()[&id].source, old_source);
    assert_eq!(a.e.project.entities()[&first], item);
    a.e.project_command(Command::Save, &mut a.panels);
    assert!(!a.e.files.view.dirty);
    let saved = a.e.project.clone();
    let folder = a.e.files.folder.clone();
    drop(a);
    let mut a = app()?;
    a.e.project_command(Command::Open(folder, None), &mut a.panels);
    a.settle();
    assert_eq!(a.e.project, saved);
    assert!(a.e.files.view.missing.is_empty());
    let chat = a.viewport.center_bottom() + vec2(0., 30.);
    a.file(&file, chat)?;
    assert_eq!(a.e.files.view.attachment, Some(id));
    assert!(!a.e.studio.active() && a.e.studio.view.chat.is_empty());
    a.click(a.locate("Kristal.gltf  ×")?);
    assert!(a.e.files.view.attachment.is_none());
    let tile = a
        .labels
        .iter()
        .find(|(name, p)| name == "Kristal.gltf" && p.y > 650. && p.x < 240.)
        .ok_or("tile")?
        .1;
    a.drag(tile, chat);
    a.click(pos2(a.viewport.center().x, 862.));
    a.events(vec![Event::Text("Bu modeli yere koy".into())]);
    a.settle();
    a.click(a.locate("Önizle")?);
    assert_eq!(a.e.visible_scene().entities().len(), 6);
    assert_eq!(a.e.project, saved);
    let apply = a.locate("Apply").or_else(|_| a.locate("Uygula"))?;
    a.click(apply);
    assert_eq!(a.e.project.entities().len(), 6);
    assert_eq!(a.panels.context_input().0, "", "the instruction is done");
    a.e.action(Action::Undo)?;
    assert_eq!(a.e.project.entities(), saved.entities());
    assert_eq!(a.e.project.resources(), saved.resources());
    Ok(())
}

fn button(pos: Pos2, button: PointerButton, pressed: bool, modifiers: Modifiers) -> Event {
    Event::PointerButton {
        pos,
        pressed,
        button,
        modifiers,
    }
}

#[test]
fn window_focus_counts_even_when_its_event_was_missed() -> Test {
    let mut a = App::new()?;
    let id = a.e.selected.ok_or("no crate")?;
    let crate_center = a.screen(a.e.project.entities()[&id].transform.translation);
    for focused in [false, true] {
        a.e.action(Action::Select(None))?;
        let mut events = |events| {
            let raw = RawInput {
                focused: false,
                events,
                ..Default::default()
            };
            a.frame(follow_focus(raw, focused), None);
        };
        events(vec![
            Event::PointerMoved(crate_center),
            mouse(crate_center, true),
        ]);
        events(vec![mouse(crate_center, false)]);
        assert_eq!(a.e.selected, focused.then_some(id));
    }
    Ok(())
}

#[test]
fn refused_drops_name_the_reason_while_hovering_and_change_nothing() -> Test {
    let mut a = App::new()?;
    let dir = tempfile::tempdir()?;
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let model = fixtures.join("Kristal.gltf");
    let png = dir.path().join("Doku.png");
    let text = dir.path().join("Notlar.txt");
    std::fs::write(&png, include_bytes!("../../../rengine_ui/assets/kanat.png"))?;
    std::fs::write(&text, "not a model")?;
    let before = a.e.project.clone();
    let view = a.viewport;
    let sky = pos2(view.left() + 40., view.top() + 60.);
    let files = pos2(90., 845.);
    let chat = view.center_bottom() + vec2(0., 60.);
    let check = |a: &mut App, paths: &[&Path], point: Pos2, reason: &str| -> Test {
        a.hover(paths, point);
        a.locate(reason)?;
        a.release(paths, point);
        assert_eq!(a.e.message, Some(Notice::error(reason.to_owned())));
        assert!(!a.e.files.view.importing && a.e.files.view.attachment.is_none());
        assert_eq!(a.e.project, before);
        a.settle();
        // The explanation stays in the status line after the drop.
        a.locate(reason)?;
        Ok(())
    };
    let one = "Drop one file here. Project Files accepts several at once.";
    let object = "Drop a texture or sound onto an object.";
    let folder = "Drop the files inside the folder instead of the folder.";
    check(&mut a, &[&model, &png], view.center(), one)?;
    check(&mut a, &[&model, &png], chat, one)?;
    check(&mut a, &[&png], sky, object)?;
    for point in [files, chat, view.center()] {
        check(&mut a, &[dir.path()], point, folder)?;
        check(&mut a, &[&text], point, crate::library::FORMAT)?;
    }
    let outside = "Drop files on the scene, Project Files or the chat.";
    check(&mut a, &[&model], pos2(700., 12.), outside)?;
    let many = vec![model.as_path(); crate::library::QUEUE + 1];
    check(&mut a, &many, files, "Drop up to 32 files at a time.")?;
    a.e.action(Action::TogglePlay)?;
    a.settle();
    let playing = "Stop Play before adding files.";
    check(&mut a, &[&model], view.center(), playing)?;
    check(&mut a, &[&model], files, playing)?;
    a.e.action(Action::TogglePlay)?;
    a.settle();
    a.click(a.locate("Room")?);
    let dialog = "Close the open window before adding files.";
    check(&mut a, &[&model], view.center(), dialog)?;
    a.events(vec![key(Key::Escape, true)]);
    a.events(vec![key(Key::Escape, false)]);
    a.settle();
    a.e.files.view.screen = rengine_ui::hub::Screen::Center;
    let closed = "Open a project first, then drop the file into it.";
    a.hover(&[&model], pos2(700., 500.));
    a.locate(closed)?;
    a.release(&[&model], pos2(700., 500.));
    assert_eq!(a.e.files.view.notice.as_deref(), Some(closed));
    assert!(!a.e.files.view.importing);
    Ok(())
}

#[test]
fn files_dropped_together_are_imported_in_order_with_one_summary() -> Test {
    let mut a = App::new()?;
    let dir = tempfile::tempdir()?;
    let demo = include_str!("../../tests/fixtures/Kristal.gltf");
    let mut paths = vec![];
    for i in 0..3 {
        let path = dir.path().join(format!("Kristal {i}.gltf"));
        std::fs::write(&path, format!("{demo}{}", " ".repeat(i)))?;
        paths.push(path);
    }
    let bad = dir.path().join("Bozuk.glb");
    std::fs::write(&bad, b"glTF")?;
    let area = pos2(90., 845.);
    let hint = |a: &mut App, paths: &[&Path], text: &str| -> Test {
        a.hover(paths, area);
        a.locate(text).map(drop)
    };
    let all: Vec<&Path> = paths.iter().map(|p| p.as_path()).collect();
    hint(&mut a, &all[..1], "Add to the project")?;
    hint(&mut a, &all, "Add 3 files to the project")?;
    a.files(&all, area)?;
    let names = |a: &App| {
        let mut names: Vec<_> =
            a.e.project
                .resources()
                .values()
                .map(|r| r.name.clone())
                .collect();
        names.sort();
        names
    };
    assert_eq!(
        names(&a),
        ["Kristal 0.gltf", "Kristal 1.gltf", "Kristal 2.gltf"]
    );
    let done = Notice::info("Added 3 files to the project.");
    assert_eq!(a.e.message, Some(done));
    // A second drop of known files adds nothing, and a broken one is named.
    let revision = a.e.project.revision();
    a.files(&[all[0], &bad], area)?;
    assert_eq!(a.e.project.revision(), revision);
    let notice = a.e.message.clone().ok_or("no summary")?;
    assert!(notice.failed && notice.text.starts_with("Could not import Bozuk.glb · "));
    a.files(&all[..1], area)?;
    let known = Notice::info("Kristal 0.gltf is already in the project.");
    assert_eq!(a.e.message, Some(known));
    Ok(())
}

#[test]
fn a_texture_goes_to_the_object_below_the_pointer() -> Test {
    let mut a = App::new()?;
    let dir = tempfile::tempdir()?;
    let png = dir.path().join("Doku.png");
    std::fs::write(&png, include_bytes!("../../../rengine_ui/assets/kanat.png"))?;
    let id = a.e.selected.ok_or("no crate")?;
    a.e.action(Action::Select(None))?;
    let target = a.screen(a.e.project.entities()[&id].transform.translation);
    a.hover(&[&png], target);
    a.locate("Apply to Supply crate")?;
    a.file(&png, target)?;
    let texture = a.e.project.entities()[&id].components.texture;
    assert_eq!(texture, a.e.project.resources().keys().next().copied());
    assert!(texture.is_some() && a.e.selected == Some(id));
    let done = Notice::info("Applied Doku.png to the object.");
    assert_eq!(a.e.message, Some(done));
    Ok(())
}

#[test]
fn viewport_menu_creates_an_object_at_the_clicked_point() -> Test {
    let mut a = App::new()?;
    a.e.project = ProjectSnapshot::default();
    a.e.selected = None;
    a.settle();
    let point = a.viewport.center() + vec2(130., 90.);
    let (_, ground) =
        a.e.camera
            .surface(a.viewport, point, &a.e.project)
            .ok_or("no ground")?;
    let secondary = |down| button(point, PointerButton::Secondary, down, Modifiers::NONE);
    a.events(vec![Event::PointerMoved(point), secondary(true)]);
    a.events(vec![secondary(false)]);
    a.settle();
    a.click(a.locate("Cylinder")?);
    let id = a.e.selected.ok_or("nothing created")?;
    let place = Vec3::from(a.e.project.entities()[&id].transform.translation);
    assert!((place - ground - Vec3::Y * 0.4).length() < 1e-3, "{place}");
    // Closing the menu without a choice forgets the point.
    a.events(vec![Event::PointerMoved(point), secondary(true)]);
    a.events(vec![secondary(false)]);
    a.settle();
    assert!(a.e.menu_point.is_some());
    a.events(vec![key(Key::Escape, true)]);
    a.events(vec![key(Key::Escape, false)]);
    a.settle();
    assert!(a.e.menu_point.is_none());
    Ok(())
}

#[test]
fn control_click_selects_several_objects_that_move_and_group_together() -> Test {
    let mut a = App::new()?;
    a.e.project = ProjectSnapshot::default();
    a.e.selected = None;
    let mut ids = vec![];
    for x in [-2., 0., 2.] {
        a.e.menu_point = Some(Vec3::X * x);
        a.e.action(Action::Spawn(Shape::Cube))?;
        ids.push(a.e.selected.ok_or("no cube")?);
    }
    a.settle();
    let place = |a: &App, i: usize| a.e.project.entities()[&ids[i]].transform.translation;
    let toggle = |a: &mut App, at: Pos2| {
        let press = |down| button(at, PointerButton::Primary, down, Modifiers::COMMAND);
        a.events(vec![Event::PointerMoved(at), press(true)]);
        a.events(vec![press(false)]);
        a.settle();
    };
    let at: Vec<Pos2> = (0..3).map(|i| a.screen(place(&a, i))).collect();
    a.click(at[0]);
    toggle(&mut a, at[1]);
    toggle(&mut a, at[2]);
    assert_eq!(a.draws.iter().filter(|d| d.selected).count(), 3);
    toggle(&mut a, at[2]);
    assert_eq!(a.draws.iter().filter(|d| d.selected).count(), 2);
    // An accidental click beside the objects keeps a selection that took several clicks.
    let beside = a.viewport.center() + vec2(0., 190.);
    toggle(&mut a, beside);
    assert_eq!(a.draws.iter().filter(|d| d.selected).count(), 2);
    let tree = a
        .labels
        .iter()
        .find(|(name, p)| name == "Cube 03" && p.x < a.viewport.left())
        .ok_or("tree row")?
        .1;
    toggle(&mut a, tree);
    toggle(&mut a, tree);
    let before = [place(&a, 0), place(&a, 1), place(&a, 2)];
    // Grab the object that was selected first, away from the handles of the last one.
    a.drag(at[0], at[0] + vec2(-40., 30.));
    let moved = |a: &App, i: usize| Vec3::from(place(a, i)) - Vec3::from(before[i]);
    assert!(moved(&a, 0).length() > 0.3);
    assert!((moved(&a, 0) - moved(&a, 1)).length() < 1e-4);
    assert_eq!(moved(&a, 2), Vec3::ZERO);
    assert_eq!(a.draws.iter().filter(|d| d.selected).count(), 2);
    a.frame(
        RawInput {
            modifiers: Modifiers::COMMAND,
            events: vec![Event::Key {
                key: Key::G,
                pressed: true,
                physical_key: None,
                repeat: false,
                modifiers: Modifiers::COMMAND,
            }],
            ..Default::default()
        },
        None,
    );
    let group = a.e.selected.ok_or("no group")?;
    let parents: Vec<_> = ids
        .iter()
        .map(|id| a.e.project.entities()[id].components.parent)
        .collect();
    assert_eq!(parents, [Some(group), Some(group), None]);
    Ok(())
}

#[test]
fn rename_keeps_the_keyboard_after_the_click_that_opens_it() -> Test {
    let mut a = App::new()?;
    a.e.project = ProjectSnapshot::default();
    a.e.selected = None;
    a.e.action(Action::Spawn(Shape::Cube))?;
    let id = a.e.selected.ok_or("no cube")?;
    let name = |a: &App| a.e.project.entities()[&id].name.clone();
    let row = |a: &App, text: &str| {
        let left = a.viewport.left();
        let mut rows = a.labels.iter().filter(|(t, p)| t == text && p.x < left);
        rows.next().map(|(_, p)| *p).ok_or("no tree row")
    };
    a.settle();
    let mut shown = "Cube 01".to_owned();
    for wanted in ["Mavi Kristal Ş", "Kırmızı Küp"] {
        let at = row(&a, &shown)?;
        let press = |down| button(at, PointerButton::Secondary, down, Modifiers::NONE);
        a.events(vec![Event::PointerMoved(at), press(true)]);
        a.events(vec![press(false)]);
        a.settle();
        // The submenu opens below the resting pointer, before the button goes down.
        let entry = a.locate("Rename")?;
        a.events(vec![Event::PointerMoved(entry)]);
        a.settle();
        a.click(entry);
        for letter in wanted.chars() {
            a.events(vec![Event::Text(letter.into())]);
        }
        a.events(vec![key(Key::Enter, true), key(Key::Enter, false)]);
        a.settle();
        assert_eq!(name(&a), wanted);
        assert!(a.locate("Rename").is_err());
        shown = wanted.into();
    }
    Ok(())
}

#[test]
fn a_group_is_a_symbol_that_selects_moves_and_frames_its_members() -> Test {
    let mut a = App::new()?;
    a.e.project = ProjectSnapshot::default();
    a.e.selected = None;
    let mut ids = vec![];
    for x in [-3., 3.] {
        a.e.menu_point = Some(Vec3::X * x);
        a.e.action(Action::Spawn(Shape::Cube))?;
        ids.push(a.e.selected.ok_or("no cube")?);
    }
    a.settle();
    assert!(a.markers().is_empty());
    a.e.action(Action::Extend(ids[0]))?;
    a.e.action(Action::Group(ids[0]))?;
    let group = a.e.selected.ok_or("no group")?;
    a.settle();
    // Nothing solid covers the members, and they show that the group is selected.
    assert_eq!(a.draws.len(), 2);
    assert!(a.draws.iter().all(|d| d.selected));
    let place = |a: &App, id| Vec3::from(a.e.project.entities()[&id].transform.translation);
    let center = a.screen(place(&a, group).into());
    let [(layer, symbol)] = a.markers()[..] else {
        return Err("one symbol expected".into());
    };
    assert!(symbol.distance(center) < 0.5);
    let title = |shape: &egui::Shape| matches!(shape, egui::Shape::Text(t) if t.galley.text() == "Perspective");
    let toolbar = a.shapes.iter().position(title).ok_or("no toolbar")?;
    assert!(layer < toolbar);

    // The symbol selects the group, and the space around it does not.
    let ground = center + vec2(0., 45.);
    a.click(ground);
    assert!(a.e.selected.is_none() && a.draws.iter().all(|d| !d.selected));
    a.click(center + vec2(9., 0.));
    assert_eq!(a.e.selected, Some(group));

    // The members and the symbol follow a drag before the button is released.
    let start = [group, ids[0], ids[1]].map(|id| place(&a, id));
    let to = center + vec2(60., 40.);
    a.events(vec![Event::PointerMoved(center), mouse(center, true)]);
    a.events(vec![Event::PointerMoved(center + vec2(12., 8.))]);
    a.events(vec![Event::PointerMoved(to)]);
    let shown = a.markers()[0].1;
    assert!(shown.distance(to) < 1., "{shown} {to}");
    assert_eq!(place(&a, group), start[0]);
    // The numbers in the inspector run along.
    a.events(vec![]);
    let (_, pose) = a.e.dragged.ok_or("no drag")?;
    let [x, _, z] = pose.translation.map(|v| format!("{v:.2}"));
    let number = |a: &App, text: &str| {
        a.labels
            .iter()
            .any(|(t, p)| t == text && p.x > a.viewport.right())
    };
    assert!(number(&a, &x) && number(&a, &z), "{:?}", a.labels);
    a.events(vec![mouse(to, false)]);
    // The image of the release already shows the final place.
    assert!(a.markers()[0].1.distance(shown) < 0.1);
    a.settle();
    assert!(a.e.dragged.is_none() && number(&a, &x) && number(&a, &z));
    let moved = [group, ids[0], ids[1]].map(|id| place(&a, id));
    let by = moved[0] - start[0];
    assert!(by.length() > 0.3 && by.y == 0.);
    assert!((moved[1] - start[1] - by).length() < 1e-4);
    assert!((moved[2] - start[2] - by).length() < 1e-4);

    // Framing the group shows both members in full.
    a.e.action(Action::Focus(group))?;
    a.settle();
    for id in &ids {
        assert!(
            a.viewport
                .shrink(10.)
                .contains(a.screen(place(&a, *id).into()))
        );
    }
    a.e.action(Action::TogglePlay)?;
    a.settle();
    assert!(a.markers().is_empty() && a.draws.len() == 2);
    Ok(())
}

#[test]
fn lights_and_cameras_never_catch_drops_or_hide_what_is_behind_them() -> Test {
    let mut a = App::new()?;
    a.e.project = ProjectSnapshot::default();
    a.e.selected = None;
    a.e.menu_point = Some(Vec3::ZERO);
    a.e.action(Action::Create(rengine_ui::Host::Light))?;
    let light = a.e.selected.ok_or("no light")?;
    a.settle();
    assert!(a.draws.is_empty());
    // A color would have no effect on it.
    a.locate("Visibility")?;
    assert!(a.locate("Material").is_err());
    let at = a.screen(a.e.project.entities()[&light].transform.translation);
    // A file dropped here lands on the ground behind the symbol.
    let (id, point) =
        a.e.camera
            .surface(a.viewport, at, &a.e.project)
            .ok_or("no ground")?;
    assert!(id.is_none() && point.y.abs() < 1e-3);
    let press = |down| button(at, PointerButton::Secondary, down, Modifiers::NONE);
    a.e.selected = None;
    a.events(vec![Event::PointerMoved(at), press(true)]);
    a.events(vec![press(false)]);
    a.settle();
    assert_eq!(a.e.selected, Some(light));
    a.locate("Duplicate    Ctrl+D")?;
    // Ticking a component in the inspector turns a shape into a symbol at once, as in Play.
    a.events(vec![key(Key::Escape, true), key(Key::Escape, false)]);
    a.e.menu_point = Some(Vec3::X * 2.);
    a.e.action(Action::Spawn(Shape::Cube))?;
    let cube = a.e.selected.ok_or("no cube")?;
    a.settle();
    assert_eq!((a.draws.len(), a.markers().len()), (1, 1));
    a.locate("Material")?;
    let mut data = a.e.project.entities()[&cube].clone();
    data.components.hud = true;
    a.e.action(Action::Edit(cube, data))?;
    a.settle();
    assert_eq!((a.draws.len(), a.markers().len()), (0, 2));
    Ok(())
}

#[test]
fn every_message_of_the_editor_runtime_has_a_turkish_text() {
    let mut count = 0;
    let mut missing = vec![];
    // The texts of the bridge have a test of their own, because programs only read English.
    for source in [
        include_str!("../application.rs"),
        include_str!("../application/devices.rs"),
        include_str!("../graphics.rs"),
        include_str!("../graphics/screen.rs"),
        include_str!("../graphics/start.rs"),
        include_str!("../graphics/store.rs"),
        include_str!("../frame.rs"),
        include_str!("cargo.rs"),
        include_str!("../export.rs"),
        include_str!("../history.rs"),
        include_str!("../interaction.rs"),
        include_str!("../library.rs"),
        include_str!("../projects.rs"),
        include_str!("../room.rs"),
        include_str!("../room/files.rs"),
        include_str!("../room/keeper.rs"),
        include_str!("../room/saved.rs"),
        include_str!("../room/scene.rs"),
        include_str!("../room/sync.rs"),
        include_str!("../room/view.rs"),
        include_str!("../room/visit.rs"),
        include_str!("../session.rs"),
        include_str!("../skills.rs"),
        include_str!("../starter.rs"),
        include_str!("../startup.rs"),
        include_str!("../studio.rs"),
        include_str!("../studio/accounts.rs"),
        include_str!("../studio/advice.rs"),
        include_str!("../studio/character.rs"),
        include_str!("../studio/chat.rs"),
        include_str!("../studio/context.rs"),
        include_str!("../studio/external.rs"),
        include_str!("../studio/preferences.rs"),
        include_str!("../studio/settings.rs"),
        include_str!("../studio/shared.rs"),
    ] {
        let code = source
            .split("#[cfg(test)]\nmod tests")
            .next()
            .unwrap_or(source);
        let mut chosen = false;
        for line in code.lines().map(str::trim).filter(|l| !l.starts_with("//")) {
            // Some older texts choose between two languages in the code itself.
            if line.ends_with("turkish {") || line.ends_with("turkish) => {") {
                chosen = true;
            } else if line.starts_with('}') && line != "} else {" {
                chosen = false;
            }
            for text in line.split('"').skip(1).step_by(2) {
                let sentence = text.starts_with(char::is_uppercase)
                    && text.contains(' ')
                    && text.ends_with('.');
                if sentence && !chosen {
                    if rengine_ui::localize(text, true) == text {
                        missing.push(text);
                    }
                    assert_eq!(rengine_ui::localize(text, false), text);
                    count += 1;
                }
            }
        }
    }
    assert!(missing.is_empty(), "no translation: {missing:#?}");
    assert!(count > 120, "only {count} messages found");
    use rengine_core::SceneError as E;
    for error in [
        E::MissingResource,
        E::Locked,
        E::InvalidParent,
        E::InvalidLighting,
        E::InvalidId,
        E::InvalidRule,
        E::InvalidBatch,
        E::InvalidName,
        E::Conflict,
        E::MissingEntity,
        E::DuplicateEntity,
        E::InvalidTransform,
        E::InvalidColor,
        E::RevisionExhausted,
    ] {
        let text = error.to_string();
        assert_ne!(rengine_ui::localize(&text, true), text);
    }
}
