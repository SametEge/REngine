//! The export from the side of the editor: threads, unsaved work, stored choices and exits.
//! Every test has its own folder. No window, no network and no other program is started.
use super::*;
use crate::library::Target as Place;
use rengine_export::{Epic, Issue, Level, Step, Target};
use rengine_ui::{
    Action,
    hub::{Command as Project, Template},
};
use std::sync::mpsc;
use tempfile::TempDir;

type Test<T = ()> = Result<T, Box<dyn std::error::Error>>;

struct Desk {
    e: EditorSession,
    panels: Panels,
    dir: TempDir,
}

impl Desk {
    fn start(dir: TempDir) -> Test<Self> {
        let mut e = EditorSession::starter()?;
        e.studio.character_dir = Some(dir.path().join("characters"));
        e.studio.start()?;
        e.start_projects();
        e.export.program = Some(dir.path().join("no program.exe"));
        let panels = Panels::default();
        Ok(Self { e, panels, dir })
    }
    /// An editor with a new saved project.
    fn new(template: Template) -> Test<Self> {
        let mut desk = Self::start(tempfile::tempdir()?)?;
        desk.project(Project::Continue)?;
        desk.create("Üç", template)?;
        Ok(desk)
    }
    fn create(&mut self, name: &str, template: Template) -> Test {
        let parent = self.dir.path().to_owned();
        self.project(Project::Create(name.into(), parent, template, 3))
    }
    fn project(&mut self, command: Project) -> Test {
        self.e.project_command(command, &mut self.panels);
        match &self.e.files.view.notice {
            Some(notice) => Err(notice.clone().into()),
            None => Ok(()),
        }
    }
    fn poll(&mut self) {
        self.e.poll_export(&mut self.panels);
    }
    fn view(&self) -> &View {
        &self.e.files.view.export
    }
    fn run(&mut self, checking: bool, work: impl FnOnce(&Progress) -> Ended + Send + 'static) {
        let view = &mut self.e.files.view.export;
        self.e.export.run(view, checking, work);
    }
    /// Poll like the frames of the editor until this is true.
    fn until(&mut self, done: impl Fn(&Self) -> bool) -> Test {
        let begin = Instant::now();
        while begin.elapsed() < Duration::from_secs(60) {
            self.poll();
            if done(self) {
                return Ok(());
            }
            thread::sleep(Duration::from_millis(4));
        }
        Err("the work did not end".into())
    }
    fn wait(&mut self) -> Test {
        self.until(|desk| desk.view().work.is_none())
    }
    /// The reason of the editor for its refusal.
    fn refusal(&self) -> Option<&'static str> {
        match self.view().outcome {
            Some(Err(Failure::Editor(reason))) => Some(reason),
            _ => None,
        }
    }
    fn reopen(&mut self) -> Test {
        let folder = self.e.files.folder.clone();
        self.project(Project::Center)?;
        self.project(Project::Open(folder, None))
    }
}

/// Wait for the cancel button and then for the test.
fn patient(progress: &Progress, released: &mpsc::Receiver<()>) {
    while !progress.cancelled() {
        thread::sleep(Duration::from_millis(1));
    }
    let _ = released.recv();
}

/// An export in the editor of any test. It ends when the answer is dropped.
pub(crate) fn occupy(e: &mut EditorSession) -> mpsc::Sender<()> {
    let (release, released) = mpsc::channel();
    let view = &mut e.files.view.export;
    e.export.run(view, false, move |_| {
        let _ = released.recv();
        Ended::Exported(Err(ExportError::Cancelled))
    });
    release
}

fn visible(report: &Report) -> Option<usize> {
    report.issues.iter().find_map(|issue| match issue {
        Issue::StartScene(_, count) => Some(*count),
        _ => None,
    })
}

#[test]
fn only_the_saved_project_is_checked_and_never_in_a_frame() -> Test {
    let mut desk = Desk::new(Template::Course)?;
    assert!(desk.view().stored && !desk.e.export.busy());
    desk.e.export_command(Command::Check(false));
    let work = desk.view().work.ok_or("no work")?;
    assert!(work.checking && !work.stopping && work.step == Step::Check);
    assert!(desk.e.export.busy());
    desk.wait()?;
    assert!(!desk.e.export.busy() && desk.view().outcome.is_none());
    let report = desk.view().report.as_ref().ok_or("no report")?;
    let blockers: Vec<_> = report.of(Level::Blocker).collect();
    assert_eq!(blockers, [&Issue::ProgramMissing]);
    let won = |issue: &Issue| matches!(issue, Issue::Finished(3, 3, _));
    assert!(report.issues.iter().any(won), "{report:?}");
    let count = visible(report).ok_or("no start scene")?;

    // An open change is neither checked nor exported behind the back of the author.
    let scene = desk.e.files.folder.join("scene.json");
    let saved = fs::read(&scene)?;
    desk.e.action(Action::AddPickup)?;
    desk.e.export_command(Command::Check(false));
    assert_eq!(desk.refusal(), Some(UNSAVED));
    desk.e.export_command(Command::Start(Settings::default()));
    assert_eq!(desk.refusal(), Some(UNSAVED));
    assert!(!desk.e.export.busy() && fs::read(&scene)? == saved);
    desk.e.export_command(Command::Check(true));
    assert!(desk.view().outcome.is_none() && !desk.e.files.view.dirty);
    assert!(fs::read(&scene)? != saved);
    desk.wait()?;
    let report = desk.view().report.as_ref().ok_or("no report")?;
    assert_eq!(visible(report), Some(count + 1));

    desk.e.action(Action::TogglePlay)?;
    desk.e.export_command(Command::Check(false));
    assert_eq!(desk.refusal(), Some(OCCUPIED));
    desk.e.export_command(Command::Start(Settings::default()));
    assert_eq!(desk.refusal(), Some(OCCUPIED));
    assert!(desk.view().work.is_none());
    Ok(())
}

#[test]
fn results_of_older_files_do_not_survive_a_change_and_a_save() -> Test {
    let mut desk = Desk::new(Template::Course)?;
    desk.e.export_command(Command::Check(false));
    desk.wait()?;
    assert!(desk.view().report.is_some());
    // A change without the window, for example by a request that was still running.
    desk.e.action(Action::AddPickup)?;
    desk.e.sync_files();
    let blocked = ExportError::Blocked(Report { issues: vec![] });
    desk.e.files.view.export.outcome = Some(Err(Failure::Export(blocked)));
    desk.poll();
    assert!(desk.view().report.is_none() && desk.view().outcome.is_none());
    desk.project(Project::Save)?;
    desk.e.sync_files();
    desk.poll();
    assert!(!desk.e.files.view.dirty && desk.view().report.is_none());
    Ok(())
}

/// The end of a room writes the copy of a guest without a frame in between.
#[test]
fn a_save_without_a_frame_ends_the_results_of_older_files() -> Test {
    let mut desk = Desk::new(Template::Course)?;
    desk.e.export_command(Command::Check(false));
    desk.wait()?;
    // The same content again changes nothing about the results.
    desk.project(Project::Save)?;
    assert!(desk.view().report.is_some());
    let blocked = ExportError::Blocked(Report { issues: vec![] });
    desk.e.files.view.export.outcome = Some(Err(Failure::Export(blocked)));
    desk.e.action(Action::AddPickup)?;
    desk.project(Project::Save)?;
    assert!(desk.view().report.is_none() && desk.view().outcome.is_none());
    // A check that is still running has read the older files as well.
    let (release, released) = mpsc::channel::<()>();
    desk.run(true, move |_| {
        let _ = released.recv();
        Ended::Checked(Ok(Report { issues: vec![] }))
    });
    desk.e.action(Action::AddPickup)?;
    desk.project(Project::Save)?;
    drop(release);
    desk.wait()?;
    assert!(desk.view().report.is_none() && desk.view().outcome.is_none());
    desk.e.export_command(Command::Check(false));
    desk.wait()?;
    assert!(desk.view().report.is_some());
    Ok(())
}

/// A later start of the program opens its project in the same window.
#[test]
fn a_project_from_outside_does_not_end_a_running_export() -> Test {
    let mut desk = Desk::new(Template::Course)?;
    let first = desk.e.files.folder.clone();
    desk.project(Project::Center)?;
    desk.create("Dört", Template::Empty)?;
    let open = desk.e.files.folder.clone();
    let release = occupy(&mut desk.e);
    desk.e.open_outside(&open, &mut desk.panels);
    assert!(desk.e.message.is_none() && desk.e.files.view.notice.is_none());
    desk.e.open_outside(&first, &mut desk.panels);
    assert_eq!(desk.e.files.folder, open);
    let said = desk.e.message.take().ok_or("no message")?;
    assert!(said.failed && said.text.ends_with(RUNNING), "{}", said.text);
    let turkish = rengine_ui::localize(&said.text, true);
    assert!(!turkish.contains("export"), "{turkish}");
    assert!(desk.view().work.is_some_and(|work| !work.stopping));
    drop(release);
    desk.wait()?;
    desk.e.open_outside(&first, &mut desk.panels);
    assert_eq!(desk.e.files.folder, first);
    Ok(())
}

#[test]
fn a_scene_without_a_folder_asks_for_a_project() -> Test {
    let mut e = EditorSession::starter()?;
    assert!(!e.files.view.export.stored);
    let settings = Settings::default();
    for command in [Command::Check(true), Command::Start(settings)] {
        e.export_command(command);
        let outcome = e.files.view.export.outcome.take();
        assert!(matches!(outcome, Some(Err(Failure::Editor(NO_FOLDER)))));
        assert!(!e.export.busy());
    }
    // Without a place for the choices nothing is written.
    e.export_command(Command::Close(Settings::default()));
    assert!(e.export.writer.is_none() && e.export.kept.is_none());
    Ok(())
}

#[test]
fn a_missing_file_stops_the_export_before_anything_is_written() -> Test {
    let mut desk = Desk::new(Template::Course)?;
    let source = desk.dir.path().join("Şövalye.gltf");
    fs::write(&source, include_str!("../../tests/fixtures/Kristal.gltf"))?;
    let place = Place::Scene([1., 0., 2.], None);
    desk.e.begin_import(Some(source), place, None);
    let begin = Instant::now();
    while desk.e.files.view.importing {
        desk.e.poll_import();
        assert!(begin.elapsed() < Duration::from_secs(20));
        thread::sleep(Duration::from_millis(4));
    }
    desk.project(Project::Save)?;
    for file in fs::read_dir(desk.e.files.folder.join("assets"))? {
        fs::remove_file(file?.path())?;
    }
    let folder = desk.dir.path().join("Çıktı");
    fs::create_dir(&folder)?;
    desk.e.export_command(Command::Start(Settings {
        folder: folder.clone(),
        ..Settings::default()
    }));
    assert!(desk.view().work.is_some_and(|work| !work.checking));
    desk.wait()?;
    let Some(Err(Failure::Export(ExportError::Blocked(report)))) = &desk.view().outcome else {
        return Err(format!("{:?}", desk.view().outcome).into());
    };
    let missing = |issue: &Issue| match issue {
        Issue::AssetMissing(name, objects) => name.contains("Şövalye") && objects.len() == 1,
        _ => false,
    };
    assert!(report.issues.iter().any(missing), "{report:?}");
    assert_eq!(fs::read_dir(folder)?.count(), 0);
    Ok(())
}

#[test]
fn a_cancelled_export_ends_at_a_safe_point_and_says_so() -> Test {
    let mut desk = Desk::new(Template::Empty)?;
    let (release, released) = mpsc::channel();
    desk.run(false, move |progress| {
        patient(progress, &released);
        Ended::Exported(Err(ExportError::Cancelled))
    });
    desk.poll();
    assert!(desk.view().work.is_some_and(|work| !work.stopping));
    // Nothing starts beside a running export.
    desk.e.export_command(Command::Start(Settings::default()));
    desk.e.export_command(Command::Check(false));
    desk.poll();
    assert!(desk.view().work.is_some_and(|work| !work.checking));
    desk.e.export_command(Command::Cancel);
    desk.poll();
    assert!(desk.view().work.is_some_and(|work| work.stopping));
    release.send(())?;
    desk.wait()?;
    let outcome = &desk.view().outcome;
    let cancelled = Failure::Export(ExportError::Cancelled);
    assert_eq!(
        format!("{outcome:?}"),
        format!("{:?}", Some(Err::<(), _>(cancelled)))
    );
    desk.e.export_command(Command::Again);
    assert!(desk.view().outcome.is_none());

    // Cancelled checks leave no message, because nothing was wanted from them.
    let (release, released) = mpsc::channel();
    desk.run(true, move |progress| {
        patient(progress, &released);
        Ended::Checked(Err(Cancelled))
    });
    desk.e.export_command(Command::Cancel);
    release.send(())?;
    desk.wait()?;
    assert!(desk.view().outcome.is_none() && desk.view().report.is_none());
    Ok(())
}

#[test]
fn a_broken_thread_becomes_a_readable_failure() -> Test {
    let mut desk = Desk::new(Template::Empty)?;
    desk.run(false, |_| std::panic::resume_unwind(Box::new("test")));
    desk.wait()?;
    assert_eq!(desk.refusal(), Some(STOPPED));
    assert!(!desk.e.export.busy());
    Ok(())
}

#[test]
fn another_project_never_receives_the_result_of_the_one_before() -> Test {
    let mut desk = Desk::new(Template::Empty)?;
    let (release, released) = mpsc::channel();
    desk.run(false, move |progress| {
        patient(progress, &released);
        Ended::Exported(Err(ExportError::Verify))
    });
    desk.project(Project::Center)?;
    desk.create("İki", Template::Empty)?;
    desk.poll();
    assert!(desk.view().work.is_none() && desk.view().stored && !desk.e.export.busy());
    assert_eq!(desk.e.export.leaving.len(), 1);
    release.send(())?;
    desk.until(|desk| desk.e.export.leaving.is_empty())?;
    assert!(desk.view().outcome.is_none());
    Ok(())
}

#[test]
fn closing_the_window_or_the_editor_ends_the_work() -> Test {
    let mut desk = Desk::new(Template::Empty)?;
    let (release, released) = mpsc::channel();
    desk.run(true, move |progress| {
        patient(progress, &released);
        Ended::Checked(Ok(Report { issues: vec![] }))
    });
    desk.e.export_command(Command::Close(Settings::default()));
    assert!(desk.view().work.is_none() && !desk.e.export.busy());
    release.send(())?;
    desk.until(|desk| desk.e.export.leaving.is_empty())?;
    assert!(desk.view().report.is_none());

    // The editor waits until half a game is removed again.
    let half = desk.dir.path().join("half a game");
    fs::write(&half, "")?;
    let path = half.clone();
    desk.run(false, move |progress| {
        while !progress.cancelled() {
            thread::sleep(Duration::from_millis(1));
        }
        thread::sleep(Duration::from_millis(60));
        let _ = fs::remove_file(path);
        Ended::Exported(Err(ExportError::Cancelled))
    });
    let Desk { e, dir, .. } = desk;
    drop(e);
    assert!(!half.exists());
    dir.close()?;
    Ok(())
}

#[test]
fn choices_return_in_their_own_project_and_never_enter_it() -> Test {
    let mut desk = Desk::new(Template::Empty)?;
    let first = desk.e.files.folder.clone();
    let scene = fs::read(first.join("scene.json"))?;
    let settings = Settings {
        target: Target::Epic,
        folder: "D:/Oyunlar".into(),
        turkish: true,
        instructions_turkish: true,
        epic: Epic {
            product: "urun-1".into(),
            ..Epic::default()
        },
        ..Settings::default()
    };
    let later = Settings {
        version: "1.1.0".into(),
        ..settings.clone()
    };
    desk.e.export_command(Command::Close(settings));
    desk.e.export_command(Command::Close(later.clone()));
    desk.project(Project::Center)?;
    desk.create("İki", Template::Empty)?;
    assert!(desk.e.export.kept.is_none() && !desk.e.export.unseen);
    assert_eq!(fs::read(first.join("scene.json"))?, scene);

    // A new start of the editor finds them too.
    let Desk { e, dir, .. } = desk;
    drop(e);
    let mut desk = Desk::start(dir)?;
    desk.project(Project::Open(first, None))?;
    let kept = Settings {
        instructions_turkish: false,
        ..later
    };
    assert_eq!(desk.e.export.kept, Some(kept));
    assert!(desk.e.export.unseen);
    desk.poll();
    assert!(!desk.e.export.unseen);
    Ok(())
}

#[test]
fn old_and_damaged_choices_do_not_stop_the_editor() -> Test {
    let mut desk = Desk::new(Template::Empty)?;
    let file = desk.e.export.file.clone().ok_or("no file")?;
    assert!(file.starts_with(desk.dir.path()) && !file.exists());
    fs::create_dir_all(file.parent().ok_or("no folder")?)?;
    fs::write(&file, r#"{"target":"steam","steam_app":"480","later":[1]}"#)?;
    desk.reopen()?;
    let expected = Settings {
        target: Target::Steam,
        steam_app: "480".into(),
        ..Settings::default()
    };
    assert_eq!(desk.e.export.kept, Some(expected));
    for damaged in ["{ damaged".to_owned(), " ".repeat(STORED + 1)] {
        fs::write(&file, damaged)?;
        desk.reopen()?;
        assert!(desk.e.export.kept.is_none() && !desk.e.export.unseen);
        assert!(desk.view().stored);
    }
    // The next choices replace the damaged file.
    desk.e.export_command(Command::Close(Settings::default()));
    desk.reopen()?;
    assert_eq!(desk.e.export.kept, Some(Settings::default()));
    Ok(())
}

#[test]
fn the_checks_fill_a_bar_of_their_own() {
    let progress = Progress::default();
    let nowhere = Path::new("no such project");
    let report = rengine_export::check(nowhere, nowhere, &Settings::default(), &progress);
    assert!(report.is_ok_and(|report| report.blocked()));
    assert_eq!(state(&progress, true).share, 1.);
    assert!((state(&progress, false).share - CHECKS).abs() < 0.001);
    progress.cancel();
    assert!(state(&progress, true).stopping);
}

#[test]
fn the_file_manager_gets_one_quoted_path() {
    let game = Path::new("C:\\Oyun Klasörü, 2\\Üç.zip");
    let folder = Path::new("C:\\Oyun Klasörü, 2\\Uc-Steam");
    let selected = "/select,\"C:\\Oyun Klasörü, 2\\Üç.zip\"";
    assert_eq!(explorer(game, true), selected);
    assert_eq!(explorer(folder, false), "\"C:\\Oyun Klasörü, 2\\Uc-Steam\"");
}

#[test]
fn a_chosen_folder_reaches_the_window_and_a_closed_one_changes_nothing() -> Test {
    let mut desk = Desk::new(Template::Empty)?;
    let (sender, chosen) = sync_channel(1);
    desk.e.export.browsing = Some(chosen);
    desk.poll();
    assert!(desk.view().browsing && desk.e.export.busy());
    sender.send("D:/Oyunlar".into())?;
    desk.poll();
    assert!(!desk.view().browsing && !desk.e.export.busy());
    let (sender, chosen) = sync_channel(1);
    desk.e.export.browsing = Some(chosen);
    drop(sender);
    desk.poll();
    assert!(!desk.view().browsing && desk.view().outcome.is_none());
    Ok(())
}
