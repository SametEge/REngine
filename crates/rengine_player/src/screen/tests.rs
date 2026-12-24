use std::collections::BTreeMap;

use egui::Modifiers;
use rengine_core::{EntityUid, ProjectSnapshot, SceneOp};
use rengine_game::course;

use super::*;

type Check = Result<(), Box<dyn std::error::Error>>;
const TICK: Duration = Duration::from_millis(17);

struct Bench {
    screen: Screen,
    ctx: Context,
    held: Vec<Key>,
    size: egui::Vec2,
    focused: bool,
    texts: Vec<String>,
    buttons: BTreeMap<String, Rect>,
}

fn key(key: Key, pressed: bool, modifiers: Modifiers) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers,
    }
}

impl Bench {
    fn new(scene: ProjectSnapshot, turkish: bool) -> Result<Self, SimulationError> {
        Ok(Self {
            screen: Screen::new(Package {
                title: "Kristal Avı".into(),
                turkish,
                scene,
                flames: vec![],
                models: BTreeMap::new(),
                images: BTreeMap::new(),
                clips: BTreeMap::new(),
            })?,
            ctx: Context::default(),
            held: vec![],
            size: vec2(1280., 720.),
            focused: true,
            texts: vec![],
            buttons: BTreeMap::new(),
        })
    }

    fn frame(&mut self, events: Vec<Event>) -> Result<(), SimulationError> {
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
            focused: self.focused,
            events,
            ..Default::default()
        };
        let output = self
            .screen
            .frame(&self.ctx, raw, TextureId::default(), TICK)?;
        self.texts.clear();
        self.buttons.clear();
        fn collect(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
            match shape {
                egui::Shape::Vec(list) => list.iter().for_each(|s| collect(s, out)),
                egui::Shape::Text(t) => {
                    // A window without the keyboard gets one picture, so nothing may fade in.
                    assert!(t.opacity_factor > 0.99, "{}", t.galley.job.text);
                    let area = t.galley.rect.translate(t.pos.to_vec2());
                    out.push((t.galley.job.text.clone(), area));
                }
                _ => {}
            }
        }
        let mut found = vec![];
        for item in &output.shapes {
            collect(&item.shape, &mut found);
        }
        for (text, area) in found {
            // Everything that a person must read stays inside the window.
            assert!(
                Rect::from_min_size(Pos2::ZERO, self.size).contains_rect(area),
                "{text} {area:?}"
            );
            self.buttons.insert(text.clone(), area);
            self.texts.push(text);
        }
        Ok(())
    }

    fn press(&mut self, wanted: Key) -> Result<(), SimulationError> {
        self.frame(vec![key(wanted, true, Modifiers::NONE)])?;
        self.frame(vec![key(wanted, false, Modifiers::NONE)])
    }

    fn hold(&mut self, wanted: Key, frames: usize) -> Result<(), SimulationError> {
        self.held.push(wanted);
        self.frame(vec![key(wanted, true, Modifiers::NONE)])?;
        for _ in 0..frames {
            self.frame(vec![])?;
        }
        self.frame(vec![key(wanted, false, Modifiers::NONE)])
    }

    fn click(&mut self, pos: Pos2, button: PointerButton) -> Result<(), SimulationError> {
        let event = |pressed| Event::PointerButton {
            pos,
            button,
            pressed,
            modifiers: Modifiers::NONE,
        };
        self.frame(vec![Event::PointerMoved(pos)])?;
        self.frame(vec![event(true)])?;
        self.frame(vec![event(false)])
    }

    fn choose(&mut self, text: &str) -> Result<(), Box<dyn std::error::Error>> {
        let area = self.buttons.get(text).ok_or("no such button")?;
        Ok(self.click(area.center(), PointerButton::Primary)?)
    }

    fn position(&self) -> Vec3 {
        self.screen
            .game
            .round()
            .map_or(Vec3::ZERO, |round| round.position)
    }

    fn shows(&self, text: &str) -> bool {
        self.texts.iter().any(|t| t.contains(text))
    }
}

/// The template with four coins, one of them added by hand.
fn four_coins() -> Result<ProjectSnapshot, rengine_core::SceneError> {
    let mut scene = course::build(3, true)?;
    scene.edit(&[SceneOp::SpawnEntity {
        entity: EntityUid::generate(),
        data: course::coin(3, Some(1), true),
    }])?;
    Ok(scene)
}

#[test]
fn walking_forward_collects_four_coins_wins_and_starts_again() -> Check {
    let mut bench = Bench::new(four_coins()?, true)?;
    bench.frame(vec![])?;
    assert!(bench.shows("Skor 0 / 4") && bench.shows("Hepsini topla ve bitişe ulaş"));
    assert_eq!(bench.screen.coins(), 4);
    bench.hold(Key::W, 200)?;
    assert_eq!(bench.screen.mode, Mode::Won);
    assert_eq!(bench.screen.coins(), 0);
    bench.frame(vec![])?;
    assert!(bench.shows("Kazandın!") && bench.shows("Skor 4 / 4"));
    assert!(!bench.shows("Devam et"));
    // Escape has nothing to resume after the end.
    bench.press(Key::Escape)?;
    assert_eq!(bench.screen.mode, Mode::Won);
    bench.choose("Yeniden oyna")?;
    assert_eq!(bench.screen.mode, Mode::Playing);
    assert_eq!(bench.screen.coins(), 4);
    bench.frame(vec![])?;
    assert!(bench.shows("Skor 0 / 4") && !bench.shows("Kazandın!"));
    bench.hold(Key::ArrowUp, 200)?;
    assert_eq!(bench.screen.mode, Mode::Won);
    bench.frame(vec![])?;
    bench.choose("Çıkış")?;
    assert!(bench.screen.quit);
    Ok(())
}

#[test]
fn escape_opens_a_menu_that_stops_the_game_and_works_with_the_keyboard() -> Check {
    let mut bench = Bench::new(four_coins()?, false)?;
    bench.hold(Key::S, 10)?;
    bench.press(Key::Escape)?;
    assert_eq!(bench.screen.mode, Mode::Paused);
    assert!(bench.shows("Kristal Avı") && bench.shows("Resume") && bench.shows("Score 0 / 4"));
    let still = bench.position();
    bench.hold(Key::W, 30)?;
    assert_eq!(bench.position(), still);
    bench.press(Key::Escape)?;
    assert_eq!(bench.screen.mode, Mode::Playing);
    bench.press(Key::Escape)?;
    // The first entry has the keyboard, so Enter continues.
    bench.press(Key::Enter)?;
    assert_eq!(bench.screen.mode, Mode::Playing);
    bench.press(Key::Escape)?;
    bench.press(Key::ArrowDown)?;
    bench.press(Key::Enter)?;
    assert_eq!(bench.screen.mode, Mode::Playing);
    assert_eq!(bench.position(), Vec3::new(0., 0.5, 4.), "started again");
    // Without a sound in the scene there is nothing to switch off.
    bench.press(Key::Escape)?;
    assert!(!bench.shows("Sound"));
    assert!(!bench.screen.quit);
    Ok(())
}

#[test]
fn losing_the_keyboard_pauses_and_never_leaves_a_key_down() -> Check {
    let mut bench = Bench::new(four_coins()?, false)?;
    bench.frame(vec![key(Key::W, true, Modifiers::NONE)])?;
    bench.frame(vec![])?;
    bench.focused = false;
    bench.frame(vec![Event::WindowFocused(false)])?;
    assert_eq!(bench.screen.mode, Mode::Paused);
    bench.focused = true;
    bench.frame(vec![Event::WindowFocused(true)])?;
    assert_eq!(bench.screen.mode, Mode::Paused, "waits for the person");
    bench.press(Key::Enter)?;
    let still = bench.position();
    for _ in 0..20 {
        bench.frame(vec![])?;
    }
    assert_eq!(bench.position(), still);
    Ok(())
}

#[test]
fn full_screen_keys_do_not_press_the_marked_button() -> Check {
    let mut bench = Bench::new(four_coins()?, true)?;
    bench.press(Key::Escape)?;
    bench.frame(vec![key(Key::Enter, true, Modifiers::ALT)])?;
    assert!(bench.screen.fullscreen);
    assert_eq!(bench.screen.mode, Mode::Paused);
    bench.frame(vec![])?;
    assert!(bench.shows("Pencerede göster"));
    bench.press(Key::F11)?;
    assert!(!bench.screen.fullscreen);
    bench.frame(vec![])?;
    bench.choose("Tam ekran")?;
    assert!(bench.screen.fullscreen);
    assert_eq!(bench.screen.mode, Mode::Paused);
    Ok(())
}

#[test]
fn a_click_walks_and_the_other_button_turns_the_view() -> Check {
    let mut bench = Bench::new(four_coins()?, false)?;
    bench.frame(vec![])?;
    let matrix = bench.screen.view.view_projection(1280. / 720.);
    let ndc = matrix.project_point3(Vec3::new(1.5, 0., 4.));
    let target = pos2((ndc.x + 1.) * 640., (1. - ndc.y) * 360.);
    bench.click(target, PointerButton::Primary)?;
    for _ in 0..60 {
        bench.frame(vec![])?;
    }
    assert!((bench.position() - Vec3::new(1.5, 0.5, 4.)).length() < 0.02);
    let before = *bench.screen.view();
    let event = |pressed| Event::PointerButton {
        pos: pos2(600., 300.),
        button: PointerButton::Secondary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    bench.frame(vec![Event::PointerMoved(pos2(600., 300.)), event(true)])?;
    bench.frame(vec![Event::PointerMoved(pos2(700., 300.))])?;
    bench.frame(vec![event(false)])?;
    assert!((bench.screen.view().yaw - before.yaw + 0.6).abs() < 1e-3);
    // The keys follow the new direction, and the wheel moves the view closer.
    let turned = bench.screen.view().ground_direction(Vec3::NEG_Z);
    let from = bench.position();
    bench.hold(Key::W, 10)?;
    let walked = (bench.position() - from).normalize();
    assert!((walked - turned).length() < 0.01);
    let wheel = Event::MouseWheel {
        unit: egui::MouseWheelUnit::Line,
        delta: vec2(0., 3.),
        modifiers: Modifiers::NONE,
    };
    bench.frame(vec![wheel])?;
    for _ in 0..20 {
        bench.frame(vec![])?;
    }
    assert!(bench.screen.view().distance < before.distance);
    Ok(())
}

#[test]
fn french_keys_labels_and_a_small_window_are_respected() -> Check {
    let mut scene = four_coins()?;
    scene.edit(&[SceneOp::Scene {
        command: rengine_core::SceneCommand::AlternateKeys(true),
    }])?;
    let mut label = course::coin(0, None, true);
    label.gameplay = None;
    label.name = "Şövalyenin Işığı".into();
    label.components.hud = true;
    let mut hidden = label.clone();
    hidden.name = "Gizli not".into();
    hidden.components.hidden = true;
    let ops = [label, hidden].map(|data| SceneOp::SpawnEntity {
        entity: EntityUid::generate(),
        data,
    });
    scene.edit(&ops)?;
    let mut bench = Bench::new(scene, true)?;
    bench.size = vec2(640., 400.);
    bench.frame(vec![])?;
    assert!(bench.shows("ZQSD") && bench.shows("Şövalyenin Işığı"));
    assert!(!bench.shows("Gizli not"));
    let from = bench.position();
    bench.hold(Key::W, 5)?;
    assert_eq!(bench.position(), from);
    bench.hold(Key::Z, 5)?;
    assert!(bench.position().z < from.z);
    bench.press(Key::Escape)?;
    for text in ["Devam et", "Baştan başla", "Tam ekran", "Çıkış"] {
        assert!(bench.shows(text), "{text}");
    }
    // The label is text in the picture and not a shape in the scene.
    let mut shapes = vec![];
    bench.screen.instances(&mut shapes);
    assert_eq!(shapes.len(), bench.screen.game.objects().count() - 2);
    Ok(())
}

#[test]
fn a_scene_without_a_player_can_be_looked_at() -> Check {
    let mut scene = ProjectSnapshot::default();
    let mut cube = course::coin(0, None, false);
    cube.gameplay = None;
    scene.edit(&[SceneOp::SpawnEntity {
        entity: EntityUid::generate(),
        data: cube,
    }])?;
    let mut bench = Bench::new(scene, false)?;
    let before = *bench.screen.view();
    bench.hold(Key::D, 20)?;
    let after = *bench.screen.view();
    let moved = after.pivot - before.pivot;
    assert!(moved.length() > 1. && moved.y == 0.);
    assert!(moved.normalize().dot(before.ground_direction(Vec3::X)) > 0.999);
    assert!(!bench.shows("Score"));
    Ok(())
}

#[test]
fn a_held_key_counts_once() -> Check {
    let mut bench = Bench::new(four_coins()?, true)?;
    let hold = |bench: &mut Bench, wanted, modifiers| -> Check {
        // Windows repeats the key about thirty times a second.
        for _ in 0..10 {
            bench.frame(vec![key(wanted, true, modifiers)])?;
        }
        Ok(bench.frame(vec![key(wanted, false, modifiers)])?)
    };
    hold(&mut bench, Key::Escape, Modifiers::NONE)?;
    assert_eq!(bench.screen.mode, Mode::Paused);
    hold(&mut bench, Key::Escape, Modifiers::NONE)?;
    assert_eq!(bench.screen.mode, Mode::Playing);
    hold(&mut bench, Key::F11, Modifiers::NONE)?;
    assert!(bench.screen.fullscreen);
    hold(&mut bench, Key::Enter, Modifiers::ALT)?;
    assert!(!bench.screen.fullscreen);
    Ok(())
}

#[test]
fn a_key_held_while_winning_chooses_nothing_in_the_menu() -> Check {
    let mut bench = Bench::new(four_coins()?, true)?;
    // The course seen from the other side, so that the arrow points down the menu.
    bench.screen.view.yaw += std::f32::consts::PI;
    for _ in 0..200 {
        bench.frame(vec![key(Key::ArrowDown, true, Modifiers::NONE)])?;
    }
    assert_eq!(bench.screen.mode, Mode::Won);
    bench.frame(vec![key(Key::ArrowDown, false, Modifiers::NONE)])?;
    bench.press(Key::Enter)?;
    assert!(!bench.screen.quit && !bench.screen.fullscreen);
    assert_eq!(
        bench.screen.mode,
        Mode::Playing,
        "Play again was still marked"
    );
    Ok(())
}

#[test]
fn a_minimized_window_pauses_without_a_picture() -> Check {
    let mut bench = Bench::new(four_coins()?, true)?;
    bench.frame(vec![key(Key::W, true, Modifiers::NONE)])?;
    bench.screen.pause();
    assert!(!bench.screen.moving());
    bench.frame(vec![
        Event::WindowFocused(false),
        Event::WindowFocused(true),
    ])?;
    assert!(bench.shows("Devam et"));
    // A won game stays won.
    bench.press(Key::Escape)?;
    bench.hold(Key::W, 200)?;
    bench.screen.pause();
    assert_eq!(bench.screen.mode, Mode::Won);
    Ok(())
}

#[test]
fn a_mouse_button_held_while_leaving_the_window_does_not_stay_down() -> Check {
    let mut bench = Bench::new(four_coins()?, true)?;
    let press = |button, pos| {
        let modifiers = Modifiers::NONE;
        let pressed = true;
        let down = Event::PointerButton {
            pos,
            button,
            pressed,
            modifiers,
        };
        vec![Event::PointerMoved(pos), down]
    };
    let (start, end) = (pos2(600., 200.), pos2(700., 200.));
    let down = |bench: &Bench, button| bench.ctx.input(|i| i.pointer.button_down(button));
    // Alt+Tab while the view turns.
    bench.frame(press(PointerButton::Secondary, start))?;
    assert!(down(&bench, PointerButton::Secondary));
    bench.screen.pause();
    bench.frame(vec![])?;
    assert!(!down(&bench, PointerButton::Secondary));
    bench.choose("Devam et")?;
    assert_eq!(bench.screen.mode, Mode::Playing);
    let before = bench.screen.view().yaw;
    bench.frame(press(PointerButton::Primary, start))?;
    bench.frame(vec![Event::PointerMoved(end)])?;
    assert_eq!(bench.screen.view().yaw, before);
    // The same on an entry of the menu, which must not count as a choice.
    bench.screen.pause();
    bench.frame(vec![])?;
    let quit = bench.buttons.get("Çıkış").ok_or("no last entry")?.center();
    bench.frame(press(PointerButton::Primary, quit))?;
    bench.screen.pause();
    bench.frame(vec![])?;
    assert!(!bench.screen.quit);
    bench.choose("Çıkış")?;
    assert!(bench.screen.quit);
    Ok(())
}

#[test]
fn the_wheel_also_works_while_running() -> Check {
    let mut bench = Bench::new(four_coins()?, true)?;
    bench.frame(vec![Event::PointerMoved(pos2(600., 300.))])?;
    let before = bench.screen.view().distance;
    let wheel = |modifiers| Event::MouseWheel {
        unit: egui::MouseWheelUnit::Line,
        delta: vec2(0., 3.),
        modifiers,
    };
    let raw = |events| RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280., 720.))),
        focused: true,
        modifiers: Modifiers::SHIFT,
        events,
        ..Default::default()
    };
    let ctx = bench.ctx.clone();
    let texture = TextureId::default();
    let first = raw(vec![wheel(Modifiers::SHIFT)]);
    let _ = bench.screen.frame(&ctx, first, texture, TICK)?;
    for _ in 0..20 {
        let _ = bench.screen.frame(&ctx, raw(vec![]), texture, TICK)?;
    }
    assert!(bench.screen.view().distance < before - 0.1);
    Ok(())
}

#[test]
fn the_longest_names_fit_into_the_smallest_window() -> Check {
    let mut scene = four_coins()?;
    for n in 0..2 {
        let mut label = course::coin(0, None, true);
        label.gameplay = None;
        // Sixty-four characters are the limit of a name.
        label.name = format!("{n} Şövalyenin Işığı {}", "Ğ".repeat(45));
        label.components.hud = true;
        scene.edit(&[SceneOp::SpawnEntity {
            entity: EntityUid::generate(),
            data: label,
        }])?;
    }
    for turkish in [true, false] {
        for title in ["W".repeat(48), "Büyük Kristal Avı ".repeat(2)] {
            let mut bench = Bench::new(scene.clone(), turkish)?;
            bench.screen.package.title = title.clone();
            bench.size = vec2(640., 400.);
            bench.frame(vec![])?;
            assert!(bench.shows("Esc: "));
            bench.press(Key::Escape)?;
            let top = bench.buttons.get(&title).ok_or("no title")?.top();
            let last = if turkish { "Çıkış" } else { "Quit" };
            let bottom = bench.buttons.get(last).ok_or("no last entry")?.bottom();
            // The scene has no sound here. Its entry needs 47 more points, the frame 27.
            assert!(bottom - top + 47. + 2. * 27. <= 400., "{top} to {bottom}");
        }
    }
    Ok(())
}
