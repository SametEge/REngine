//! The way of an author through the export window, with real frames, threads and checks.
use super::*;
use rengine_ui::hub::{Command as Project, Template};
use std::{path::PathBuf, time::Instant};
use tempfile::TempDir;

/// An editor with a new saved course and no player program.
fn project(dir: &TempDir, turkish: bool, coins: u8) -> Test<App> {
    let mut a = App::new()?;
    a.e.studio.character_dir = Some(dir.path().join("characters"));
    a.e.studio.start()?;
    a.e.start_projects();
    // Saved like in the project center, because every opened project reads it again.
    a.e.request(rengine_ui::Request::Language(turkish));
    a.e.export.program = Some(dir.path().join("no program.exe"));
    let create = Project::Create("Üç".into(), dir.path().into(), Template::Course, coins);
    for command in [Project::Continue, create] {
        a.e.project_command(command, &mut a.panels);
        assert!(a.e.files.view.notice.is_none());
    }
    a.settle();
    Ok(a)
}

/// Press the topmost text with this name, because the window lies above the rest.
fn press(a: &mut App, name: &str) -> Test {
    let place = a.labels.iter().rev().find(|(text, _)| text == name);
    let place = place.map(|(_, p)| *p);
    a.click(place.ok_or_else(|| format!("Missing {name}: {:?}", a.labels))?);
    Ok(())
}

fn wait(a: &mut App, part: &str) -> Test {
    let begin = Instant::now();
    while begin.elapsed() < Duration::from_secs(300) {
        a.events(vec![]);
        if a.labels.iter().any(|(text, _)| text.contains(part)) {
            a.settle();
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    Err(format!("Missing {part}: {:?}", a.labels).into())
}

fn escape(a: &mut App) {
    a.events(vec![key(Key::Escape, true)]);
    a.events(vec![key(Key::Escape, false)]);
    a.settle();
}

#[test]
fn the_window_checks_saves_and_remembers_from_the_first_button_on() -> Test {
    let dir = tempfile::tempdir()?;
    let mut a = project(&dir, false, 3)?;
    press(&mut a, "Export")?;
    wait(&mut a, "1 problem stops the export.")?;
    press(&mut a, "Export")?;
    assert!(a.e.files.view.export.work.is_none() && a.e.files.view.export.outcome.is_none());
    escape(&mut a);
    assert!(a.e.files.view.export.report.is_none());

    a.e.action(Action::AddPickup)?;
    a.settle();
    press(&mut a, "Export")?;
    assert!(a.e.files.view.export.work.is_none());
    press(&mut a, "Save and check")?;
    wait(&mut a, "1 problem stops the export.")?;
    assert!(!a.e.files.view.dirty);

    // The choices come back with the project.
    press(&mut a, "Steam")?;
    press(&mut a, "1234560")?;
    a.events(vec![Event::Text("480".into())]);
    escape(&mut a);
    let folder = a.e.files.folder.clone();
    for command in [Project::Center, Project::Open(folder, None)] {
        a.e.project_command(command, &mut a.panels);
        a.settle();
    }
    press(&mut a, "Export")?;
    wait(&mut a, "Depot ID")?;
    assert!(a.labels.iter().any(|(text, _)| text == "480"));
    Ok(())
}

/// Builds two real games and starts them like the export does, without a window. Run
/// `cargo build -p rengine_player` first, and then this test with `--ignored`.
#[test]
#[ignore = "needs the built player program"]
fn a_course_with_a_turkish_asset_becomes_a_game_for_a_friend_and_for_steam() -> Test {
    let test = std::env::current_exe()?;
    let mut beside = test.ancestors().map(|dir| dir.join("rengine_player.exe"));
    let program = beside.find(|program| program.is_file());
    let program: PathBuf = program.ok_or("build the player program first")?;
    let dir = tempfile::tempdir()?;
    let mut a = project(&dir, true, 3)?;
    a.e.export.program = Some(program);
    // The template ends at three coins. An author adds the fourth one and its rule by hand.
    a.e.action(Action::AddPickup)?;
    a.settle();
    press(&mut a, "Kural ekle")?;
    a.settle();
    let source = dir.path().join("Şövalye.gltf");
    let crystal = include_str!("../../../tests/fixtures/Kristal.gltf");
    std::fs::write(&source, crystal)?;
    let place = a.viewport.center() + vec2(0., 90.);
    a.file(&source, place)?;
    let games = dir.path().join("Çıktı");
    std::fs::create_dir(&games)?;

    press(&mut a, "Dışa aktar")?;
    press(&mut a, "Kaydet ve denetle")?;
    wait(&mut a, "Oyun yine de dışa aktarılabilir.")?;
    a.panels.export_to(games.clone());
    a.settle();
    press(&mut a, "Dışa aktar")?;
    assert!(a.e.export.busy());
    wait(&mut a, "Oyun hazır")?;
    let game = match &a.e.files.view.export.outcome {
        Some(Ok(game)) => game,
        other => return Err(format!("{other:?}").into()),
    };
    assert_eq!(game.path, games.join("Üç.zip"));
    assert_eq!((game.test.models, game.test.error.as_deref()), (1, None));
    let trial = game.test.trial.as_ref().ok_or("trial")?;
    assert_eq!((trial.score, trial.goal), (4, 4));
    let zip = std::fs::read(&game.path)?;
    assert!(zip.starts_with(b"PK") && zip.len() as u64 == game.bytes);

    press(&mut a, "Seçimlere dön")?;
    press(&mut a, "Steam")?;
    for (hint, text) in [("1234560", "480"), ("1234561", "481")] {
        press(&mut a, hint)?;
        a.events(vec![Event::Text(text.into())]);
        a.settle();
    }
    press(&mut a, "Dışa aktar")?;
    wait(&mut a, "Hiçbir şey yüklenmedi.")?;
    let folder = games.join("Uc-Steam");
    assert!(folder.is_dir() && games.join("Üç.zip").is_file());
    // Only the two results are left in the folder of the author.
    assert_eq!(std::fs::read_dir(&games)?.count(), 2);
    Ok(())
}
