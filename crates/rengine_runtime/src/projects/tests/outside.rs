//! Projects from the command line or a later start, and profiles that cannot be used.
use super::*;
use rengine_ui::localize;

/// Two saved projects. The first one is open without changes.
fn two(dir: &Path) -> Check<(EditorSession, PathBuf, PathBuf)> {
    let mut e = course(dir)?;
    let first = e.files.folder.clone();
    e.transition(Command::Center)?;
    let name = "Boş".to_owned();
    e.transition(Command::Create(name, dir.to_owned(), Template::Empty, 1))?;
    let second = e.files.folder.clone();
    e.transition(Command::Center)?;
    e.transition(Command::Open(first.clone(), None))?;
    Ok((e, first, second))
}

fn text(notice: Option<&Notice>) -> &str {
    notice.map_or("", |n| n.text.as_ref())
}

#[test]
fn a_named_project_opens_from_every_screen_without_changes() -> Check {
    let dir = tempfile::tempdir()?;
    let mut panels = Panels::default();
    let (mut e, first, second) = two(dir.path())?;
    e.open_outside(&second, &mut panels);
    assert!(e.files.view.screen == Screen::Editor && e.files.folder == second);
    assert!(!e.files.reset_panels && e.message.is_none() && e.files.view.notice.is_none());
    drop(e);
    // A new user starts with a project and skips the welcome, now and later.
    let profile = dir.path().join("REngine");
    let mut e = session(&profile)?;
    assert!(e.files.view.screen == Screen::Welcome);
    e.open_outside(&first.join(SCENE), &mut panels);
    assert!(e.files.view.screen == Screen::Editor && e.files.folder == first);
    drop(e);
    let mut e = session(&profile)?;
    assert!(e.files.view.screen == Screen::Center);
    assert_eq!(e.files.view.recent[0].folder, first);
    e.open_outside(&first, &mut panels);
    assert!(e.files.view.screen == Screen::Editor);
    Ok(())
}

#[test]
fn the_open_project_stays_as_it_is() -> Check {
    let dir = tempfile::tempdir()?;
    let mut panels = Panels::default();
    let (mut e, first, second) = two(dir.path())?;
    e.action(Action::AddPickup)?;
    let (edited, coin) = (e.project.clone(), e.selected);
    // The same folder in other words, as another program may spell it.
    let detour = second.join("..").join(first.file_name().ok_or("name")?);
    for same in [first.clone(), first.join(SCENE), detour] {
        e.open_outside(&same, &mut panels);
        assert!(e.files.view.screen == Screen::Editor, "{}", same.display());
        assert_eq!((&e.project, e.selected), (&edited, coin));
        assert!(e.unsaved() && e.message.is_none());
    }
    e.action(Action::Undo)?;
    assert!(!e.unsaved());
    Ok(())
}

#[test]
fn unsaved_work_is_asked_about_before_the_next_project_opens() -> Check {
    let dir = tempfile::tempdir()?;
    let mut panels = Panels::default();
    let (mut e, first, second) = two(dir.path())?;
    e.action(Action::AddPickup)?;
    let edited = e.project.clone();
    e.open_outside(&second, &mut panels);
    assert!(e.files.view.screen == Screen::Confirm);
    assert_eq!(e.project, edited);
    // Staying forgets the other project.
    e.project_command(Command::Cancel, &mut panels);
    assert!(e.files.view.screen == Screen::Editor && e.unsaved());
    e.project_command(Command::Center, &mut panels);
    e.project_command(Command::Leave(false), &mut panels);
    assert!(e.files.view.screen == Screen::Center);
    // Saving leads on to the other project.
    e.open_outside(&first, &mut panels);
    e.action(Action::AddPickup)?;
    let edited = e.project.clone();
    e.open_outside(&second, &mut panels);
    e.project_command(Command::Leave(true), &mut panels);
    assert!(e.files.view.screen == Screen::Editor && e.files.folder == second);
    assert!(e.files.view.notice.is_none());
    e.open_outside(&first, &mut panels);
    assert!(e.project.same_content(&edited));
    // If saving fails, the question and the other project stay.
    e.action(Action::AddPickup)?;
    e.open_outside(&second, &mut panels);
    let scene = first.join(SCENE);
    let before = fs::read(&scene)?;
    fs::write(&scene, b"other editor")?;
    e.project_command(Command::Leave(true), &mut panels);
    assert!(e.files.view.screen == Screen::Confirm && e.files.view.notice.is_some());
    fs::write(&scene, before)?;
    e.project_command(Command::Leave(true), &mut panels);
    assert!(e.files.view.screen == Screen::Editor && e.files.folder == second);
    Ok(())
}

#[test]
fn a_project_named_during_the_question_about_closing_keeps_the_editor_open() -> Check {
    let dir = tempfile::tempdir()?;
    let mut panels = Panels::default();
    let (mut e, _, second) = two(dir.path())?;
    e.action(Action::AddPickup)?;
    assert!(!e.request_exit());
    e.open_outside(&second, &mut panels);
    assert!(e.files.view.screen == Screen::Confirm);
    e.project_command(Command::Leave(true), &mut panels);
    assert!(!e.files.exit);
    assert!(e.files.view.screen == Screen::Editor && e.files.folder == second);
    // Closing works as before afterwards.
    e.action(Action::Create(Host::Empty))?;
    assert!(!e.request_exit());
    e.project_command(Command::Leave(false), &mut panels);
    assert!(e.files.exit);
    Ok(())
}

#[test]
fn a_project_that_cannot_open_changes_nothing_and_is_named() -> Check {
    let dir = tempfile::tempdir()?;
    let mut panels = Panels::default();
    let (mut e, first, second) = two(dir.path())?;
    e.action(Action::AddPickup)?;
    let edited = e.project.clone();
    let broken = dir.path().join("Bozuk");
    fs::create_dir(&broken)?;
    fs::write(broken.join(SCENE), b"{")?;
    let gone = dir.path().join("Yok");
    let relative = PathBuf::from("Kale");
    for (path, reason) in [
        (&gone, MISSING),
        (&broken, INVALID),
        (&relative, "Choose the full path of the project folder."),
    ] {
        e.open_outside(path, &mut panels);
        assert!(e.files.view.screen == Screen::Editor && e.unsaved());
        assert_eq!(e.project, edited);
        let shown = text(e.message.as_ref());
        assert!(shown.contains(&path.display().to_string()), "{shown}");
        assert!(shown.ends_with(reason), "{shown}");
        let turkish = localize(shown, true);
        assert!(turkish.contains(" açılamadı · "), "{turkish}");
        assert!(!turkish.contains(reason), "{turkish}");
    }
    // A running game is not stopped by another program.
    e.action(Action::TogglePlay)?;
    e.open_outside(&second, &mut panels);
    assert!(e.play.is_some() && e.files.view.screen == Screen::Editor);
    assert!(text(e.message.as_ref()).contains("Stop Play"));
    e.action(Action::TogglePlay)?;
    e.project_command(Command::Save, &mut panels);
    e.project_command(Command::Center, &mut panels);
    e.open_outside(&gone, &mut panels);
    assert!(e.files.view.screen == Screen::Center);
    let notice = e.files.view.notice.as_deref().unwrap_or_default();
    assert!(
        notice.contains("Yok") && notice.ends_with(MISSING),
        "{notice}"
    );
    // The next command clears the notice, and a good project still opens.
    e.open_outside(&first, &mut panels);
    assert!(e.files.view.notice.is_none() && e.files.folder == first);
    // A new user keeps the welcome.
    let mut e = session(&dir.path().join("REngine"))?;
    e.open_outside(&gone, &mut panels);
    assert!(e.files.view.screen == Screen::Welcome && e.files.view.notice.is_some());
    Ok(())
}

#[test]
fn a_start_without_a_user_folder_says_so_and_still_opens_projects() -> Check {
    let dir = tempfile::tempdir()?;
    let mut panels = Panels::default();
    let (_, first, _) = two(dir.path())?;
    let mut e = EditorSession::starter()?;
    e.start_projects();
    assert!(e.files.view.screen == Screen::Center);
    let notice = e.files.view.notice.clone().ok_or("no notice")?;
    assert_ne!(localize(&notice, true), notice);
    e.open_outside(&first, &mut panels);
    assert!(e.files.view.screen == Screen::Editor && e.files.folder == first);
    e.action(Action::AddPickup)?;
    e.project_command(Command::Save, &mut panels);
    assert!(!e.unsaved());
    // Nothing lands in the folder in which the program was started.
    for name in crate::startup::PERSONAL.into_iter().chain([SCENE]) {
        assert!(!Path::new(name).exists(), "{name}");
    }
    Ok(())
}

#[test]
fn a_profile_that_cannot_be_written_is_named_at_the_start() -> Check {
    let dir = tempfile::tempdir()?;
    let mut panels = Panels::default();
    let (_, first, _) = two(dir.path())?;
    let profile = dir.path().join("REngine");
    fs::write(&profile, b"a file is in the way")?;
    let mut e = session(&profile)?;
    let notice = e.files.view.notice.clone().ok_or("no notice")?;
    assert!(notice.contains(&profile.display().to_string()), "{notice}");
    let turkish = localize(&notice, true);
    assert!(turkish.contains(" klasörüne yazılamadı · "), "{turkish}");
    assert!(!turkish.contains("Settings"), "{turkish}");
    e.open_outside(&first, &mut panels);
    assert!(e.files.view.screen == Screen::Editor && e.files.folder == first);
    assert_eq!(fs::read(&profile)?, b"a file is in the way");
    Ok(())
}

#[test]
fn the_uninstaller_knows_everything_beside_the_projects() -> Check {
    let dir = tempfile::tempdir()?;
    let mut panels = Panels::default();
    let profile = dir.path().join("REngine");
    let mut e = session(&profile)?;
    let projects = e.files.view.parent.clone();
    e.project_command(Command::Continue, &mut panels);
    let name = "Kale".to_owned();
    let create = Command::Create(name, projects.clone(), Template::Course, 3);
    e.project_command(create, &mut panels);
    e.request(rengine_ui::Request::Language(false));
    let settings = e.studio.view.settings.clone();
    e.request(rengine_ui::Request::SaveSettings(settings));
    assert!(e.studio.view.settings_warning.is_none());
    e.action(Action::AddPickup)?;
    e.project_command(Command::Save, &mut panels);
    drop(e);
    let mut known = 0;
    for entry in fs::read_dir(&profile)? {
        let path = entry?.path();
        if path != projects {
            let name = path.file_name().and_then(|n| n.to_str()).ok_or("name")?;
            assert!(crate::startup::PERSONAL.contains(&name), "{name}");
            known += 1;
        }
    }
    assert!(known >= 3, "only {known} entries");
    Ok(())
}
