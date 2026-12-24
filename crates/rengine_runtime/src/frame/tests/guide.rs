//! The first game exactly as `docs/guide/first-game.md` tells it, in English and in Turkish. A
//! reader looks for the names of the guide in their order, and presses them in real frames. When
//! a button gets another name or place, this test fails and the guide needs the same change.
use super::*;
use egui::MouseWheelUnit;
use rengine_core::Gameplay;
use rengine_export::{Finished, Report, SelfTest};
use rengine_game::course::Round;
use rengine_ui::hub::Screen;
use std::{path::PathBuf, time::Instant};

const GUIDES: [&str; 2] = [
    include_str!("../../../../../docs/guide/first-game.md"),
    include_str!("../../../../../docs/guide/first-game.tr.md"),
];
/// Setup is a program of its own, so its buttons are only looked up here.
const SETUP: &str = include_str!("../../../../../installer/setup/src/view.rs");
const CRYSTAL: &str = include_str!("../../../tests/fixtures/Kristal.gltf");

/// The same words in English and in Turkish.
type Words = [&'static str; 2];

/// Someone who follows the guide in one language.
struct Reader {
    a: App,
    /// Place of the language in [`GUIDES`] and [`Words`].
    language: usize,
    /// Every name that the guide used so far.
    names: Vec<&'static str>,
}

/// REngine as it opens with the settings and projects in a folder.
fn open(dir: &Path) -> Test<App> {
    let mut a = App::new()?;
    a.e.studio.character_dir = Some(dir.join("characters"));
    a.e.studio.start()?;
    a.e.start_projects();
    a.settle();
    Ok(a)
}

/// A straight apostrophe is as good as a curved one.
fn plain(text: &str) -> String {
    text.replace('’', "'")
}

/// The bold names of a guide: first those in the numbered steps, then those around them.
fn bold(guide: &'static str) -> [Vec<&'static str>; 2] {
    let mut names = [vec![], vec![]];
    for part in guide.split("\n## ") {
        let around = !part.starts_with(|c: char| c.is_ascii_digit());
        names[usize::from(around)].extend(part.split("**").skip(1).step_by(2));
    }
    names
}

impl Reader {
    fn new(a: App, turkish: bool) -> Self {
        Self {
            a,
            language: turkish.into(),
            names: vec![],
        }
    }

    /// Find a bold name of the guide on the screen. The topmost one counts, because a window lies
    /// above the rest. A star behind a name marks changes that are not saved.
    fn see(&mut self, words: Words) -> Test<Pos2> {
        let name = words[self.language];
        self.names.push(name);
        let found = |text: &str| plain(text.trim_end_matches(" *")) == plain(name);
        let place = self.a.labels.iter().rev().find(|(text, _)| found(text));
        let place = place.map(|(_, place)| *place);
        place.ok_or_else(|| format!("Missing {name}: {:?}", self.a.labels).into())
    }

    fn press(&mut self, words: Words) -> Test {
        let place = self.see(words)?;
        self.a.click(place);
        Ok(())
    }

    /// Wait for a message.
    fn wait(&mut self, words: Words) -> Test {
        let part = plain(words[self.language]);
        let begin = Instant::now();
        while begin.elapsed() < Duration::from_secs(300) {
            if self
                .a
                .labels
                .iter()
                .any(|(text, _)| plain(text).contains(&part))
            {
                return Ok(());
            }
            self.a.events(vec![]);
            std::thread::sleep(Duration::from_millis(2));
        }
        Err(format!("Missing {part}: {:?}", self.a.labels).into())
    }

    /// Wait for a message that the guide quotes.
    fn read(&mut self, words: Words) -> Test {
        self.quoted(words);
        self.wait(words)
    }

    /// Words between quotation marks in the guide.
    fn quoted(&self, words: Words) -> &'static str {
        let text = words[self.language];
        let guide = plain(GUIDES[self.language]);
        assert!(guide.contains(&format!("“{}”", plain(text))), "{text}");
        text
    }

    /// Move the pointer over the scene while a button is held down.
    fn turn(&mut self, with: PointerButton) {
        let from = self.a.viewport.center();
        let to = from + vec2(90., 40.);
        let none = Modifiers::NONE;
        self.a.events(vec![
            Event::PointerMoved(from),
            button(from, with, true, none),
        ]);
        self.a.events(vec![Event::PointerMoved(to)]);
        self.a.events(vec![button(to, with, false, none)]);
        self.a.settle();
    }

    /// The symbols above the scene tell their names while the pointer rests on them.
    fn symbol(&mut self, words: Words) -> Test<Pos2> {
        let from = self
            .a
            .locate(["Perspective", "Perspektif"][self.language])?;
        for step in 0..20 {
            let place = from + vec2(12. * step as f32, 0.);
            self.a.events(vec![Event::PointerMoved(place)]);
            for _ in 0..25 {
                self.a.events(vec![]);
            }
            let name = words[self.language];
            if self.a.labels.iter().any(|(text, _)| text == name) {
                self.see(words)?;
                return Ok(place);
            }
        }
        Err(format!("Missing {words:?}").into())
    }

    /// Wait until the ball is where it should be, with a key held down or after a click.
    fn walk(&mut self, held: Option<Key>, there: impl Fn(&Round) -> bool) -> Test {
        let keys = |down| held.map(|held| key(held, down)).into_iter().collect();
        for _ in 0..200 {
            self.a.events(keys(true));
            if self.a.e.round().is_some_and(&there) {
                self.a.events(keys(false));
                return Ok(());
            }
        }
        let place = self.a.e.round().map(|round| (round.position, round.score));
        Err(format!("{held:?} ends at {place:?}").into())
    }

    /// Place and rule of the coin with this name.
    fn coin(&self, words: Words) -> Test<(EntityUid, [f32; 3], Option<Gameplay>)> {
        let name = self.quoted(words);
        let mut objects = self.a.e.project.entities().iter();
        let coin = objects.find(|(_, data)| data.name == name);
        let (id, data) = coin.ok_or_else(|| format!("no {name}"))?;
        Ok((*id, data.transform.translation, data.gameplay))
    }
}

/// The way through the whole guide. Without the program of the finished game, the last page of
/// the export is shown for a file that does not exist.
fn first_game(turkish: bool, program: Option<PathBuf>) -> Test {
    let dir = tempfile::tempdir()?;
    let mut r = Reader::new(open(dir.path())?, turkish);

    // 1. Open REngine
    for [english, turkish] in [
        ["Install", "Kur"],
        ["REngine is ready", "REngine hazır"],
        ["Open REngine", "REngine'i aç"],
    ] {
        let both = format!("t(\"{english}\", \"{turkish}\")");
        assert!(SETUP.contains(&both), "Setup has no {both}");
    }
    r.names.push(["Install", "Kur"][r.language]);
    r.quoted(["REngine is ready", "REngine hazır"]);
    r.names.push(["Open REngine", "REngine'i aç"][r.language]);
    assert!(r.a.e.files.view.screen == Screen::Welcome);
    r.press(["English", "Türkçe"])?;
    r.read(["Welcome to REngine", "REngine'e hoş geldiniz"])?;

    // 2. Create the project
    r.press(["Start with a course", "Parkurla başla"])?;
    r.press(["New project", "Yeni proje"])?;
    r.press(["Collect and finish", "Topla ve bitir"])?;
    let field = r.see(["Project name", "Proje adı"])? + vec2(0., 34.);
    r.a.click(field);
    let title = r.quoted(["Coin Run", "Altın Yolu"]);
    let all = |pressed| Event::Key {
        key: Key::A,
        pressed,
        physical_key: None,
        repeat: false,
        modifiers: Modifiers::CTRL | Modifiers::COMMAND,
    };
    r.a.events(vec![all(true)]);
    r.a.events(vec![all(false), Event::Text(title.into())]);
    r.a.settle();
    r.see(["Coins at the start", "Başlangıç altını"])?;
    r.press(["Create project", "Proje oluştur"])?;
    let view = &r.a.e.files.view;
    assert!(view.screen == Screen::Editor, "{:?}", r.a.labels);
    assert_eq!(view.title, title);
    let coins = |a: &App| {
        let objects = a.e.project.entities().values();
        let coin = |role: &Option<Gameplay>| matches!(role, Some(Gameplay::Collectible { .. }));
        objects.filter(|data| coin(&data.gameplay)).count()
    };
    assert_eq!(coins(&r.a), 3);

    // 3. Look around
    r.see(["Scene", "Sahne"])?;
    r.see(["Inspector", "Özellikler"])?;
    let camera = |a: &App| a.e.camera.view_projection(1.);
    let island = |a: &App| {
        let things = [
            [0., 4.],
            [0., 2.],
            [0., 0.],
            [0., -2.],
            [-1.5, -5.],
            [1.5, -5.],
        ];
        things.map(|[x, z]| a.viewport.contains(a.screen([x, 0.5, z])))
    };
    assert_eq!(island(&r.a), [true; 6]);
    let first = camera(&r.a);
    r.turn(PointerButton::Secondary);
    let turned = camera(&r.a);
    assert_ne!(turned, first);
    r.a.events(vec![Event::MouseWheel {
        unit: MouseWheelUnit::Line,
        delta: vec2(0., 3.),
        modifiers: Modifiers::NONE,
    }]);
    r.a.settle();
    let closer = camera(&r.a);
    assert_ne!(closer, turned);
    r.turn(PointerButton::Middle);
    assert_ne!(camera(&r.a), closer);
    let arrow = r.symbol(["Reset camera", "Kamerayı sıfırla"])?;
    r.a.click(arrow);
    assert_eq!(island(&r.a), [true; 6]);
    assert_eq!(camera(&r.a), first);

    // 4. Move a coin
    let middle = ["Coin 02", "Altın 02"];
    let (id, before, _) = r.coin(middle)?;
    let aside = [1.5, before[1], before[2]];
    let (from, to) = (r.a.screen(before), r.a.screen(aside));
    r.a.drag(from, to);
    r.a.inspector(id, r.quoted(middle));
    let moved = r.coin(middle)?.1;
    assert!(
        (Vec3::from(moved) - Vec3::from(aside)).length() < 0.3,
        "{moved:?}"
    );
    r.see(["Position", "Konum"])?;
    r.press(["Undo", "Geri al"])?;
    assert_eq!(r.coin(middle)?.1, before);
    r.a.drag(from, to);
    assert_eq!(r.coin(middle)?.1, moved);

    // 5. Add a fourth coin
    r.press(["+ Add a coin", "+ Toplanabilir ekle"])?;
    let new = ["Coin 04", "Altın 04"];
    let (id, place, rule) = r.coin(new)?;
    assert_eq!(place, before);
    assert_eq!(rule, Some(Gameplay::Collectible { points: None }));
    r.a.inspector(id, new[r.language]);
    r.read([
        "It gives no points until you add the rule.",
        "Kural eklenene kadar puan vermez.",
    ])?;
    r.press(["Add the rule", "Kural ekle"])?;
    let rule = r.coin(new)?.2;
    assert_eq!(rule, Some(Gameplay::Collectible { points: Some(1) }));

    // 6. Play and win
    let scene = r.a.e.project.entities().clone();
    r.press(["Play", "Oynat"])?;
    r.read(["Score 0 / 4", "Skor 0 / 4"])?;
    let ground = r.a.screen([0., 0., 1.5]);
    r.a.click(ground);
    r.walk(None, |round| round.score == 1)?;
    r.walk(Some(Key::W), |round| round.position.z < 0.05)?;
    r.walk(Some(Key::D), |round| round.score == 3)?;
    r.walk(Some(Key::A), |round| round.position.x < 0.05)?;
    r.walk(Some(Key::ArrowUp), |round| round.finished)?;
    r.read(["You won!", "Kazandın!"])?;
    r.wait(["Score 4 / 4", "Skor 4 / 4"])?;
    r.press(["Stop", "Durdur"])?;
    assert!(r.a.e.play.is_none());
    assert!(*r.a.e.project.entities() == scene);

    // 7. Save
    assert!(r.a.e.files.view.dirty);
    r.press(["Save", "Kaydet"])?;
    r.read(["Project saved.", "Proje kaydedildi."])?;
    assert!(!r.a.e.files.view.dirty);

    // 8. Bring in your own model
    let file = dir.path().join("Kristal.gltf");
    std::fs::write(&file, CRYSTAL)?;
    let place = r.a.screen([-2.9, 0., 1.]);
    r.a.hover(&[&file], place);
    r.a.hover(&[&file], place);
    r.read(["Place here", "Buraya yerleştir"])?;
    r.a.file(&file, place)?;
    r.read([
        "Placed Kristal.gltf in the scene.",
        "Kristal.gltf sahneye yerleştirildi.",
    ])?;
    let crystals = |a: &App| -> Vec<[f32; 3]> {
        let objects = a.e.project.entities().values();
        let models = objects.filter(|data| matches!(data.shape, Shape::Mesh(_)));
        models.map(|data| data.transform.translation).collect()
    };
    let there = crystals(&r.a);
    assert!(
        matches!(there[..], [[x, _, z]] if (x + 2.9).abs() < 0.3 && (z - 1.).abs() < 0.3),
        "{there:?}"
    );
    r.see(["Project Files", "Proje dosyaları"])?;
    r.see(["Import", "İçe aktar"])?;

    // 9. Send the game to a friend
    let games = dir.path().join("Downloads");
    std::fs::create_dir(&games)?;
    let works = program.is_some();
    r.a.e.export.program = program.or(Some(dir.path().join("no program.exe")));
    r.press(["Export", "Dışa aktar"])?;
    r.see(["Send to a friend", "Arkadaşına gönder"])?;
    r.press(["Save and check", "Kaydet ve denetle"])?;
    r.quoted([
        "1 warning. The game can still be exported.",
        "1 uyarı. Oyun yine de dışa aktarılabilir.",
    ]);
    // A program that was built for work on the engine adds a second warning.
    r.wait(match works {
        true => [
            "The game can still be exported.",
            "Oyun yine de dışa aktarılabilir.",
        ],
        false => [
            "1 problem stops the export.",
            "1 sorun dışa aktarmayı engelliyor.",
        ],
    })?;
    assert!(!r.a.e.files.view.dirty);
    r.see([
        "Folder for the finished game",
        "Oyunun kaydedileceği klasör",
    ])?;
    r.a.panels.export_to(games.clone());
    r.a.settle();
    r.press(["Export", "Dışa aktar"])?;
    assert_eq!(r.a.e.export.busy(), works);
    let result = games.join(format!("{title}.zip"));
    if !works {
        r.a.e.files.view.export.outcome = Some(Ok(Finished {
            path: result.clone(),
            bytes: 1,
            test: SelfTest::default(),
            report: Report::default(),
        }));
    }
    r.wait(["The game is ready", "Oyun hazır"])?;
    r.a.settle();
    r.see(["The game is ready", "Oyun hazır"])?;
    r.see(["Show in folder", "Klasörde göster"])?;
    match &r.a.e.files.view.export.outcome {
        Some(Ok(game)) => assert_eq!(game.path, result),
        other => return Err(format!("{other:?}").into()),
    }
    assert_eq!(result.is_file(), works);

    // What next: another day.
    let mut later = Reader::new(open(dir.path())?, turkish);
    later.see(["New project", "Yeni proje"])?;
    later.see(["My projects", "Projelerim"])?;
    let card = later.a.locate(title)?;
    later.a.click(card);
    assert!(later.a.e.files.view.screen == Screen::Editor);
    assert_eq!((coins(&later.a), crystals(&later.a)), (4, there));

    let [steps, around] = bold(GUIDES[r.language]);
    assert_eq!(r.names, steps);
    r.names.extend(later.names);
    for name in around {
        assert!(r.names.contains(&name), "nobody tried {name}");
    }
    Ok(())
}

#[test]
fn the_english_guide_leads_to_a_finished_game() -> Test {
    first_game(false, None)
}

#[test]
fn the_turkish_guide_leads_to_a_finished_game() -> Test {
    first_game(true, None)
}

/// Builds the real games and starts them like the export does, without a window. Run
/// `cargo build -p rengine_player` first, and then this test with `--ignored`.
#[test]
#[ignore = "needs the built player program"]
fn both_guides_end_with_a_real_game() -> Test {
    let test = std::env::current_exe()?;
    let mut beside = test.ancestors().map(|dir| dir.join("rengine_player.exe"));
    let program = beside.find(|program| program.is_file());
    let program = program.ok_or("build the player program first")?;
    first_game(false, Some(program.clone()))?;
    first_game(true, Some(program))
}
