//! Prepares the open project for a program. All files are read and written on threads.

use std::{
    path::PathBuf,
    sync::{Mutex, PoisonError},
    thread,
};

use rengine_mcp::{
    Agent, PROGRAM,
    setup::{Report, SetupError, State, Target},
};
use rengine_ui::connect::{Found, Manual, Setup};
use uuid::Uuid;

use super::Message;
use crate::EditorSession;

const NO_THREAD: &str = "Could not start the work. Try again.";
/// Two programs can share a file of the project, so that only one setup runs at a time.
static ONE: Mutex<()> = Mutex::new(());

/// Place of the server program next to the editor, whether it is there or not.
pub(super) fn program() -> PathBuf {
    let name = format!("{PROGRAM}{}", std::env::consts::EXE_SUFFIX);
    std::env::current_exe().map_or_else(|_| PathBuf::from(&name), |path| path.with_file_name(&name))
}

impl EditorSession {
    /// The open project. Without one there is an empty place, where only the programs of this
    /// computer can be found.
    fn target(&self) -> Option<Target> {
        let root = self.bridge.root.clone()?;
        let folder = if self.bridge.project.is_nil() {
            root.join("bridge")
        } else {
            self.files.folder.clone()
        };
        Some(Target {
            folder,
            project: self.bridge.project,
            server: self.bridge.server.clone(),
            root,
        })
    }

    pub(super) fn search_programs(&mut self) {
        let Some(target) = self.target().filter(|_| !self.bridge.searching) else {
            return;
        };
        let post = self.bridge.mailbox();
        let work = move || {
            let look = |agent| (agent, target.inspect(agent));
            let found = Agent::ALL.into_iter().map(look).collect();
            post(Message::Found(target.project, found));
        };
        let thread = thread::Builder::new().name("rengine-bridge-search".into());
        self.bridge.searching = thread.spawn(work).is_ok();
    }

    /// Add REngine to the settings of a program in the open project, or take it back.
    pub(super) fn run_setup(&mut self, agent: Agent, install: bool) {
        let Some(target) = self.target() else { return };
        let post = self.bridge.mailbox();
        let program = self.files.view.connect.programs.entry(agent).or_default();
        if program.busy {
            return;
        }
        program.problem = None;
        let work = move || {
            let _one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
            let result = if install {
                target.install(agent)
            } else {
                target.remove(agent)
            };
            // The files show what is there now, also after a failure.
            let report = result.unwrap_or_else(|problem| Report {
                problem: Some(problem),
                ..target.inspect(agent)
            });
            post(Message::Setup(target.project, agent, report));
        };
        let thread = thread::Builder::new().name("rengine-bridge-setup".into());
        program.busy = thread.spawn(work).is_ok();
        if !program.busy {
            program.problem = Some(NO_THREAD.into());
        }
    }

    pub(super) fn finish_setup(&mut self, project: Uuid, agent: Agent, report: Report) {
        // The state of another project started with a fresh entry.
        if project == self.bridge.project {
            let program = self.files.view.connect.programs.entry(agent).or_default();
            program.busy = false;
        }
        self.show_report(project, agent, report);
    }

    pub(super) fn show_report(&mut self, project: Uuid, agent: Agent, report: Report) {
        let program = self.files.view.connect.programs.entry(agent).or_default();
        program.found = if report.found { Found::Yes } else { Found::No };
        if project != self.bridge.project {
            return;
        }
        // A missing server program concerns all agents, and has its own place in the window.
        let view = &mut self.files.view.connect;
        let missing = SetupError::Program.to_string();
        match report.problem {
            Some(SetupError::Program) => view.trouble = Some(missing),
            None => _ = view.trouble.take_if(|trouble| *trouble == missing),
            Some(_) => {}
        }
        let program = view.programs.entry(agent).or_default();
        if !project.is_nil() {
            program.setup = match report.state {
                State::None => Setup::None,
                State::Done => Setup::Done,
                State::Stale => Setup::Stale,
            };
            program.files = report.files;
            program.manual = Some(Manual {
                file: report.manual.file,
                text: report.manual.text,
            });
            let problem = report.problem.filter(|p| *p != SetupError::Program);
            program.problem = problem.map(|problem| problem.to_string());
        }
    }

    /// Show the project folder in the file manager of the system.
    pub(super) fn show_folder(&self) {
        let folder = self.files.folder.clone();
        let _ = thread::Builder::new()
            .name("rengine-folder".into())
            .spawn(move || show(&folder));
    }
}

#[cfg(windows)]
fn show(folder: &std::path::Path) {
    use std::os::windows::process::CommandExt;
    let windows =
        std::env::var_os("SystemRoot").map_or_else(|| r"C:\Windows".into(), PathBuf::from);
    // Without quotes the Explorer splits a name at a comma. A path never contains quotes.
    let _ = std::process::Command::new(windows.join("explorer.exe"))
        .raw_arg(format!("\"{}\"", folder.display()))
        .status();
}

#[cfg(not(windows))]
fn show(folder: &std::path::Path) {
    let _ = std::process::Command::new("xdg-open").arg(folder).status();
}
