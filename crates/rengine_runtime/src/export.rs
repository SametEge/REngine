//! Connects the export screen with the export core. Checks, copies, other programs and the
//! stored choices belong to threads, so no frame waits for them.

use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc,
        mpsc::{Receiver, TryRecvError, sync_channel},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use rengine_export::{Cancelled, ExportError, Finished, Progress, Report, Settings, Target};
use rengine_ui::{
    Panels,
    export::{Advice, Command, Failure, View, Work, receiver},
};

use crate::{
    EditorSession,
    projects::{atomic, read},
    studio::Question,
};

/// Share of a whole export that the checks take.
const CHECKS: f32 = 0.3;
/// Largest file with stored choices.
const STORED: usize = 16 << 10;
/// Longest wait at the end of the editor for an export that removes its files.
const PATIENCE: Duration = Duration::from_secs(5);
const NO_FOLDER: &str =
    "This scene has no project folder. Create a project in the Project Center first.";
const UNSAVED: &str = "Save the project first. The export uses the saved files.";
const OCCUPIED: &str = "Stop Play or finish the current request first.";
/// Answer to everything that would open another project in the meantime.
pub(super) const RUNNING: &str = "Wait for the running export, or stop it first.";
const STOPPED: &str = "The work stopped unexpectedly. Your project did not change. Try again.";
const RECEIVER: &str =
    "The AI account changed. Read the receiver again before you send. Nothing was sent.";
const EMPTY: &str = "The AI sent an empty answer. Try again or choose another model.";

enum Ended {
    Checked(Result<Report, Cancelled>),
    Exported(Result<Finished, ExportError>),
}

struct Job {
    progress: Arc<Progress>,
    ended: Receiver<Ended>,
    thread: JoinHandle<()>,
    checking: bool,
    /// The project was written during the check, so its results describe older files.
    outdated: bool,
}

/// Local state of the export. The project never contains any of it.
#[derive(Default)]
pub(super) struct Exporter {
    job: Option<Job>,
    /// Stopped work that still removes its files.
    leaving: Vec<JoinHandle<()>>,
    browsing: Option<Receiver<PathBuf>>,
    question: Option<Question>,
    /// Place for the choices of the open project.
    file: Option<PathBuf>,
    /// Choices in that file.
    kept: Option<Settings>,
    /// The screen has not received them yet.
    unseen: bool,
    writer: Option<JoinHandle<()>>,
    /// Another player program than the one beside the editor.
    #[cfg(test)]
    pub(super) program: Option<PathBuf>,
}

impl Exporter {
    /// Something changes without any input, so the window must draw again.
    pub(super) fn busy(&self) -> bool {
        self.job.is_some() || self.browsing.is_some() || self.question.is_some()
    }

    /// Leave the project before this one and read the choices of its latest export.
    pub(super) fn open(&mut self, view: &mut View, root: &Path, key: &str) {
        self.stop();
        self.browsing = None;
        self.question = None;
        // The same project can be opened again right after its window was closed.
        if let Some(writer) = self.writer.take() {
            let _ = writer.join();
        }
        *view = View {
            stored: true,
            folder: suggestion(),
            ..View::default()
        };
        self.file = root
            .is_absolute()
            .then(|| root.join("settings/export").join(format!("{key}.json")));
        let bytes = self.file.as_deref().map(|file| read(file, STORED));
        self.kept = bytes
            .and_then(Result::ok)
            .and_then(|bytes| serde_json::from_slice(&bytes).ok());
        self.unseen = self.kept.is_some();
    }

    fn program(&self) -> PathBuf {
        #[cfg(test)]
        if let Some(program) = &self.program {
            return program.clone();
        }
        rengine_export::beside_editor()
    }

    fn run(
        &mut self,
        view: &mut View,
        checking: bool,
        work: impl FnOnce(&Progress) -> Ended + Send + 'static,
    ) {
        let progress = Arc::new(Progress::default());
        let (sender, ended) = sync_channel(1);
        let shared = progress.clone();
        let thread = thread::spawn(move || {
            // Nobody listens any more after a change of the project.
            let _ = sender.send(work(&shared));
        });
        view.outcome = None;
        view.work = Some(state(&progress, checking));
        self.job = Some(Job {
            progress,
            ended,
            thread,
            checking,
            outdated: false,
        });
    }

    /// A game is being written. Another project would end that work.
    pub(super) fn exporting(&self) -> bool {
        self.job.as_ref().is_some_and(|job| !job.checking)
    }

    /// Player program and choices for a check that an external program asks for. The numbers for
    /// the stores are those of the latest export of this project.
    pub(super) fn check_for(&self, target: Target) -> (PathBuf, Settings) {
        let settings = Settings {
            target,
            ..self.kept.clone().unwrap_or_default()
        };
        (self.program(), settings)
    }

    /// The results describe saved files that are no longer the present ones.
    pub(super) fn outdate(&mut self, view: &mut View) {
        if let Some(job) = &mut self.job {
            job.outdated |= job.checking;
        }
        view.report = None;
        if let Some(Err(Failure::Export(ExportError::Blocked(_)))) = view.outcome {
            view.outcome = None;
        }
    }

    /// End the work at its next safe point. Its result is not wanted any more.
    fn stop(&mut self) {
        if let Some(job) = self.job.take() {
            job.progress.cancel();
            self.leaving.push(job.thread);
        }
    }

    fn poll(&mut self, view: &mut View) {
        self.leaving.retain(|thread| !thread.is_finished());
        let Some(job) = &self.job else {
            return;
        };
        let outdated = job.outdated;
        let ended = match job.ended.try_recv() {
            Err(TryRecvError::Empty) => {
                view.work = Some(state(&job.progress, job.checking));
                return;
            }
            Ok(ended) => Some(ended),
            Err(TryRecvError::Disconnected) => None,
        };
        self.job = None;
        view.work = None;
        match ended {
            Some(Ended::Checked(Ok(report))) if !outdated => view.report = Some(report),
            Some(Ended::Checked(_)) => {}
            Some(Ended::Exported(result)) => {
                view.outcome = Some(result.map_err(Failure::Export));
            }
            None => view.outcome = Some(Err(Failure::Editor(STOPPED))),
        }
    }

    /// Remember the choices for the next export of this project.
    fn keep(&mut self, mut settings: Settings) {
        settings.instructions_turkish = false;
        let Some(file) = self.file.clone() else {
            return;
        };
        if self.kept.as_ref() == Some(&settings) {
            return;
        }
        self.kept = Some(settings.clone());
        let before = self.writer.take();
        self.writer = Some(thread::spawn(move || {
            // An older version must not arrive last.
            if let Some(before) = before {
                let _ = before.join();
            }
            // Without this file the next export starts with the usual choices.
            if let (Some(folder), Ok(bytes)) = (file.parent(), serde_json::to_vec_pretty(&settings))
                && fs::create_dir_all(folder).is_ok()
            {
                let _ = atomic(&file, &bytes, true);
            }
        }));
    }
}

impl Drop for Exporter {
    /// A closed editor must not leave half a game in the folder of the author.
    fn drop(&mut self) {
        self.stop();
        self.leaving.extend(self.writer.take());
        let begin = Instant::now();
        while self.leaving.iter().any(|thread| !thread.is_finished()) && begin.elapsed() < PATIENCE
        {
            thread::sleep(Duration::from_millis(5));
        }
    }
}

fn state(progress: &Progress, checking: bool) -> Work {
    let share = progress.fraction();
    Work {
        step: progress.step(),
        share: if checking {
            (share / CHECKS).min(1.)
        } else {
            share
        },
        checking,
        stopping: progress.cancelled(),
    }
}

/// A folder that people know, as long as they have not chosen one.
fn suggestion() -> PathBuf {
    std::env::var_os("USERPROFILE")
        .map(|home| Path::new(&home).join("Downloads"))
        .filter(|folder| folder.is_dir())
        .unwrap_or_default()
}

/// Arguments for the Windows file manager: a file is selected in its folder, and a folder is
/// opened. The file manager reads quotation marks in its own way, so they are written here.
#[cfg(any(windows, test))]
fn explorer(path: &Path, file: bool) -> std::ffi::OsString {
    let mut arguments = std::ffi::OsString::from(if file { "/select,\"" } else { "\"" });
    arguments.push(path);
    arguments.push("\"");
    arguments
}

#[cfg(windows)]
fn reveal(path: PathBuf) {
    use std::os::windows::process::CommandExt;
    thread::spawn(move || {
        let windows = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
        // The window of the file manager is the feedback. It also opens when the game was moved.
        let _ = std::process::Command::new(Path::new(&windows).join("explorer.exe"))
            .raw_arg(explorer(&path, path.is_file()))
            .spawn();
    });
}

#[cfg(not(windows))]
fn reveal(_: PathBuf) {}

impl EditorSession {
    /// Collect results of the threads and hand stored choices to the screen.
    pub(super) fn poll_export(&mut self, panels: &mut Panels) {
        let dirty = self.files.view.dirty;
        let (export, view) = (&mut self.export, &mut self.files.view.export);
        export.poll(view);
        if dirty {
            // The next save replaces the files that were checked.
            export.outdate(view);
        }
        if std::mem::take(&mut export.unseen)
            && let Some(settings) = export.kept.clone()
        {
            panels.restore_export(settings);
        }
        if let Some(folder) = &export.browsing {
            match folder.try_recv() {
                Err(TryRecvError::Empty) => {}
                chosen => {
                    // The other case is a window that was closed without a choice.
                    if let Ok(folder) = chosen {
                        panels.export_to(folder);
                    }
                    export.browsing = None;
                }
            }
        }
        view.browsing = export.browsing.is_some();
        if let Some(answer) = export.question.as_mut().and_then(Question::answer) {
            export.question = None;
            let Advice::Waiting(receiver) = std::mem::take(&mut view.advice) else {
                return;
            };
            view.advice = match answer {
                Ok(text) if text.trim().is_empty() => Advice::Failed(EMPTY.into()),
                Ok(text) => Advice::Answer(receiver, text.trim().into()),
                Err(reason) => Advice::Failed(reason),
            };
        }
    }

    pub(super) fn export_command(&mut self, command: Command) {
        let result = match command {
            Command::Check(save) => self.check_export(save),
            Command::Start(settings) => self.start_export(settings),
            Command::Cancel => {
                if let Some(job) = &self.export.job {
                    job.progress.cancel();
                }
                Ok(())
            }
            Command::Browse(start) => {
                self.browse(&start);
                Ok(())
            }
            Command::Reveal => {
                if let Some(Ok(game)) = &self.files.view.export.outcome {
                    reveal(game.path.clone());
                }
                Ok(())
            }
            Command::Again => {
                self.files.view.export.outcome = None;
                Ok(())
            }
            Command::Advise(consent) => {
                self.advise(consent.receiver, consent.text);
                Ok(())
            }
            Command::Dismiss => {
                self.export.question = None;
                self.files.view.export.advice = Advice::None;
                Ok(())
            }
            Command::Close(settings) => {
                self.export.stop();
                self.export.question = None;
                self.export.keep(settings);
                let view = &mut self.files.view.export;
                view.work = None;
                view.report = None;
                view.outcome = None;
                view.advice = Advice::None;
                Ok(())
            }
        };
        if let Err(reason) = result {
            self.files.view.export.outcome = Some(Err(Failure::Editor(reason)));
        }
    }

    /// Conditions for every work on the saved project.
    fn exportable(&self) -> Result<(), &'static str> {
        if self.play.is_some() {
            Err(OCCUPIED)
        } else if self.files.folder.as_os_str().is_empty() {
            Err(NO_FOLDER)
        } else {
            Ok(())
        }
    }

    fn check_export(&mut self, save: bool) -> Result<(), &'static str> {
        self.exportable()?;
        if self.export.job.is_some() {
            return Ok(());
        }
        self.sync_files();
        if self.files.view.dirty {
            if !save {
                return Err(UNSAVED);
            }
            // An unfinished request can still replace the scene.
            if self.studio.active() {
                return Err(OCCUPIED);
            }
            self.save_project()?;
            self.sync_files();
        }
        let (project, program) = (self.files.folder.clone(), self.export.program());
        let view = &mut self.files.view.export;
        view.report = None;
        view.advice = Advice::None;
        self.export.question = None;
        self.export.run(view, true, move |progress| {
            // The usual choices are for a friend. That report also fits the stores.
            let settings = Settings::default();
            Ended::Checked(rengine_export::check(
                &project, &program, &settings, progress,
            ))
        });
        Ok(())
    }

    fn start_export(&mut self, settings: Settings) -> Result<(), &'static str> {
        self.exportable()?;
        if self.export.job.is_some() {
            return Ok(());
        }
        self.sync_files();
        if self.files.view.dirty {
            return Err(UNSAVED);
        }
        self.export.keep(settings.clone());
        let (project, program) = (self.files.folder.clone(), self.export.program());
        let view = &mut self.files.view.export;
        self.export.run(view, false, move |progress| {
            Ended::Exported(rengine_export::export(
                &project, &program, &settings, progress,
            ))
        });
        Ok(())
    }

    #[cfg(windows)]
    fn browse(&mut self, start: &Path) {
        if self.export.browsing.is_some() {
            return;
        }
        let title = rengine_ui::localize("Folder for the finished game", self.turkish());
        let dialog = rfd::FileDialog::new().set_title(title).set_directory(start);
        // An owned dialog cannot get lost behind the editor.
        let dialog = match &self.window {
            Some(window) => dialog.set_parent(window.as_ref()),
            None => dialog,
        };
        let (sender, chosen) = sync_channel(1);
        self.export.browsing = Some(chosen);
        self.files.view.export.browsing = true;
        thread::spawn(move || {
            if let Some(folder) = dialog.pick_folder() {
                let _ = sender.send(folder);
            }
        });
    }

    /// The path field of the screen is the only way without a system window.
    #[cfg(not(windows))]
    fn browse(&mut self, _: &Path) {}

    /// Send the text that the author has read, but only to the receiver that was shown with it.
    fn advise(&mut self, wanted: String, text: String) {
        let view = &mut self.files.view.export;
        self.export.question = None;
        if receiver(&self.studio.view).as_ref() != Some(&wanted) {
            view.advice = Advice::Failed(RECEIVER.into());
            return;
        }
        view.advice = match self.studio.ask_about(text) {
            Ok(question) => {
                self.export.question = Some(question);
                Advice::Waiting(wanted)
            }
            Err(reason) => Advice::Failed(reason),
        };
    }
}

#[cfg(test)]
pub(crate) mod tests;
