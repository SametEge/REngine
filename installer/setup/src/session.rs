//! What the window shows and does next, without any drawing.

use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::{
        Arc,
        mpsc::{Receiver, TryRecvError, channel},
    },
    thread,
};

use semver::Version;

use crate::{
    arguments::Arguments,
    error::{Note, SetupError},
    install::{Install, install, room},
    log::Log,
    package::Package,
    places::{Installed, Places, find},
    progress::Progress,
    remove::{Removal, remove},
    system::{EDITOR, Product, System},
    text::Language,
};

/// The four things that Setup can do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Put the program on a computer without it.
    Install,
    /// Replace an older version.
    Update,
    /// Bring back missing or damaged files of the same version.
    Repair,
    /// Remove the program.
    Remove,
}

/// One page of the window.
#[derive(Debug)]
pub enum Page {
    /// Choices for a new installation.
    Install,
    /// An older version is here.
    Update,
    /// The same version is here.
    Maintain,
    /// What to remove besides the program.
    Remove,
    /// The last question before personal data is deleted.
    Confirm,
    /// The work is running.
    Working(Kind),
    /// Everything is done.
    Done(Kind, Vec<Note>),
    /// It did not work.
    Problem(SetupError),
}

/// A click that needs more than another page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Let the user choose a folder.
    Browse,
    /// Start the editor and close Setup.
    Open,
    /// Close Setup.
    Close,
}

/// Work that can be tried again.
#[derive(Clone, Debug)]
struct Task {
    kind: Kind,
    folder: PathBuf,
}

struct Work {
    progress: Arc<Progress>,
    result: Receiver<Result<Vec<Note>, SetupError>>,
}

/// Called after every progress of the work.
pub type Notify = Arc<dyn Fn() + Send + Sync>;

/// What a session needs from the outside.
pub struct Outside {
    /// Windows.
    pub system: Arc<dyn System + Send + Sync>,
    /// Folders of the user.
    pub places: Places,
    /// The program inside Setup.
    pub package: Result<Option<Package>, SetupError>,
    /// The running Setup.
    pub setup: PathBuf,
    /// A reason to do nothing at all.
    pub refusal: Option<SetupError>,
    /// Wakes the window or the quiet run.
    pub notify: Notify,
    /// The list of all steps.
    pub log: Log,
}

/// Everything that belongs to one open Setup window.
pub struct Session {
    /// Language of the window.
    pub language: Language,
    /// The present page.
    pub page: Page,
    /// Program folder of a new installation.
    pub folder: PathBuf,
    /// Why the chosen folder does not fit.
    pub folder_problem: Option<SetupError>,
    /// Shortcut on the desktop.
    pub desktop: bool,
    /// Entry in the menu of folders.
    pub folder_menu: bool,
    /// Also delete settings, chats and saved accounts.
    pub settings: bool,
    /// Also delete the listed projects.
    pub projects: bool,
    /// Projects in the usual folder.
    pub listed: Vec<PathBuf>,
    /// There are settings that could be deleted.
    pub has_settings: bool,
    /// The program that was here when Setup opened.
    pub installed: Option<Installed>,
    outside: Shared,
    task: Option<Task>,
    work: Option<Work>,
    /// Windows asked for the removal, so there is no page before it.
    only_removal: bool,
    /// Install although the computer cannot draw the editor.
    insist: bool,
    code: u8,
}

/// The parts that the window and the working thread share.
#[derive(Clone)]
struct Shared {
    system: Arc<dyn System + Send + Sync>,
    places: Places,
    package: Option<Arc<Package>>,
    setup: PathBuf,
    product: Product,
    notify: Notify,
    log: Log,
}

impl Session {
    /// Decide what the window starts with.
    pub fn new(arguments: &Arguments, outside: Outside) -> Self {
        let (package, damage) = match outside.package {
            Ok(package) => (package.map(Arc::new), SetupError::Empty),
            Err(error) => (None, error),
        };
        let shared = Shared {
            system: outside.system,
            places: outside.places,
            package,
            setup: outside.setup,
            product: arguments.product.clone(),
            notify: outside.notify,
            log: outside.log,
        };
        let installed = find(
            &*shared.system,
            &shared.places,
            &shared.product,
            &shared.setup,
        );
        let here = installed.as_ref();
        let mut this = Self {
            language: arguments.language.unwrap_or_else(Language::of_windows),
            page: Page::Install,
            folder: PathBuf::new(),
            folder_problem: None,
            desktop: arguments.desktop.unwrap_or(here.is_none_or(|i| i.desktop)),
            folder_menu: arguments
                .folder_menu
                .unwrap_or(here.is_some_and(|i| i.folder_menu)),
            settings: false,
            projects: false,
            listed: vec![],
            has_settings: false,
            installed,
            outside: shared,
            task: None,
            work: None,
            only_removal: arguments.uninstall,
            insist: arguments.insist,
            code: SetupError::Cancelled.code(),
        };
        let suggestion = this.outside.places.suggestion(&this.outside.product);
        this.choose(arguments.folder.as_ref().unwrap_or(&suggestion));
        let personal = arguments.delete_settings || arguments.delete_projects;
        if let Some(refusal) = outside.refusal {
            this.fail(refusal);
        } else if personal && !this.outside.places.may_delete_data(&this.outside.product) {
            this.fail(SetupError::Argument("--delete-… in a trial".into()));
        } else if arguments.uninstall {
            this.removal();
            this.settings = arguments.delete_settings && this.has_settings;
            this.projects = arguments.delete_projects && !this.listed.is_empty();
        } else {
            match this.first(damage) {
                Page::Problem(error) => this.fail(error),
                page => this.page = page,
            }
        }
        this.outside.log.line(format_args!(
            "{} {}, here: {}",
            this.name(),
            this.offered().map_or("-".into(), ToString::to_string),
            this.installed
                .as_ref()
                .map_or("nothing".into(), |i| format!(
                    "{} in {}",
                    i.version
                        .as_ref()
                        .map_or("damaged".into(), ToString::to_string),
                    i.folder.display()
                )),
        ));
        this
    }

    /// The page for what is already here.
    fn first(&self, damage: SetupError) -> Page {
        let version = self.installed.as_ref().map(|i| i.version.as_ref());
        match (version, self.offered()) {
            (None, Some(_)) => Page::Install,
            (Some(Some(old)), Some(new)) if old < new => Page::Update,
            (Some(Some(newer)), Some(new)) if newer > new => {
                Page::Problem(SetupError::Newer(newer.clone()))
            }
            (None, None) => Page::Problem(damage),
            // A damaged download can still remove what is here.
            _ => Page::Maintain,
        }
    }

    /// Show an error and keep its exit code.
    fn fail(&mut self, error: SetupError) {
        self.outside.log.line(&error);
        self.code = error.code();
        self.page = Page::Problem(error);
    }

    /// Version inside this Setup.
    pub fn offered(&self) -> Option<&Version> {
        self.outside.package.as_ref().map(|p| &p.manifest().version)
    }

    /// Room for the program in bytes.
    pub fn size(&self) -> u64 {
        let package = self.outside.package.as_ref();
        package.map_or(0, |p| room(p, &self.outside.setup))
    }

    /// Name of the product.
    pub fn name(&self) -> &str {
        self.outside.product.name()
    }

    /// The usual folder of projects.
    pub fn projects_folder(&self) -> PathBuf {
        self.outside.places.projects()
    }

    /// The installed editor.
    pub fn editor(&self) -> Option<PathBuf> {
        let task = self.task.as_ref().map(|t| &t.folder);
        let folder = task.or(self.installed.as_ref().map(|i| &i.folder))?;
        Some(folder.join(EDITOR))
    }

    /// The exit code when the window closes now.
    pub fn code(&self) -> u8 {
        self.code
    }

    /// Finished part and step of the running work. None means that nothing runs.
    pub fn progress(&self) -> Option<&Progress> {
        self.work.as_ref().map(|w| &*w.progress)
    }

    /// Take a folder of the user, or tell why it does not fit.
    pub fn choose(&mut self, folder: &Path) {
        let places = &self.outside.places;
        self.folder_problem = match places.program_folder(&self.outside.product, folder) {
            Ok(folder) => {
                self.folder = folder;
                None
            }
            Err(problem) => Some(problem),
        };
    }

    /// Install, update or repair.
    pub fn install(&mut self, kind: Kind) {
        let folder = match &self.installed {
            Some(installed) => installed.folder.clone(),
            None => {
                // The folder may have changed while the page was open.
                self.choose(&self.folder.clone());
                if let Some(problem) = &self.folder_problem {
                    self.outside.log.line(problem);
                    return;
                }
                self.folder.clone()
            }
        };
        self.start(Task { kind, folder });
    }

    /// Show the page with the choices of the removal. Nothing is chosen at first.
    pub fn removal(&mut self) {
        self.settings = false;
        self.projects = false;
        if self.installed.is_none() {
            self.fail(SetupError::Missing);
            return;
        }
        let places = &self.outside.places;
        if places.may_delete_data(&self.outside.product) {
            let projects = places.projects();
            self.listed = places.listed_projects();
            self.has_settings = fs::read_dir(places.data())
                .is_ok_and(|files| files.flatten().any(|f| f.path() != projects));
        }
        self.page = Page::Remove;
    }

    /// Remove the program. Chosen personal data needs one more answer.
    pub fn remove(&mut self, confirmed: bool) {
        if (self.settings || self.projects) && !confirmed {
            self.page = Page::Confirm;
        } else if let Some(installed) = &self.installed {
            self.start(Task {
                kind: Kind::Remove,
                folder: installed.folder.clone(),
            });
        }
    }

    /// Whether there is a task that can be tried again.
    pub fn can_retry(&self) -> bool {
        self.task.is_some()
    }

    /// Try the last task once more. `insist` goes on without a graphics card.
    pub fn retry(&mut self, insist: bool) {
        self.insist |= insist;
        if let Some(task) = self.task.clone() {
            self.start(task);
        }
    }

    /// Go to the page before. The first page closes the window, and running work is asked to stop.
    pub fn back(&mut self) -> Option<Action> {
        match self.page {
            Page::Working(_) => {
                if let Some(progress) = self.progress() {
                    progress.stop();
                }
            }
            Page::Confirm => self.page = Page::Remove,
            Page::Remove if !self.only_removal => self.page = Page::Maintain,
            _ => return Some(Action::Close),
        }
        None
    }

    fn start(&mut self, task: Task) {
        let (notify, log) = (self.outside.notify.clone(), self.outside.log.clone());
        log.line(format_args!("{:?} in {}", task.kind, task.folder.display()));
        let progress = Arc::new(Progress::new(move |step| {
            log.step(step);
            notify();
        }));
        let (sender, result) = channel();
        let shared = self.outside.clone();
        let (desktop, folder_menu, language) = (self.desktop, self.folder_menu, self.language);
        let (settings, insist) = (self.settings, self.insist);
        let projects = if self.projects {
            self.listed.clone()
        } else {
            vec![]
        };
        self.page = Page::Working(task.kind);
        self.task = Some(task.clone());
        self.work = Some(Work {
            progress: progress.clone(),
            result,
        });
        thread::spawn(move || {
            let result = match (task.kind, &shared.package) {
                (Kind::Remove, package) => remove(
                    &Removal {
                        system: &*shared.system,
                        places: &shared.places,
                        setup: &shared.setup,
                        product: &shared.product,
                        folder: &task.folder,
                        manifest: package.as_ref().map(|p| p.manifest()),
                        settings,
                        projects: &projects,
                    },
                    &progress,
                ),
                (_, Some(package)) => install(
                    &Install {
                        system: &*shared.system,
                        places: &shared.places,
                        package,
                        setup: &shared.setup,
                        product: &shared.product,
                        folder: &task.folder,
                        desktop,
                        folder_menu,
                        language,
                        insist,
                    },
                    &progress,
                ),
                (_, None) => Err(SetupError::Empty),
            };
            let _ = sender.send(result);
            (shared.notify)();
        });
    }

    /// Take the result of finished work.
    pub fn poll(&mut self) {
        let Some(work) = &self.work else {
            return;
        };
        let result = match work.result.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => {
                let error = io::Error::other("the work broke off");
                Err(SetupError::File(self.outside.setup.clone(), error))
            }
        };
        self.work = None;
        let kind = self.task.as_ref().map_or(Kind::Install, |t| t.kind);
        match result {
            Ok(notes) => {
                for note in &notes {
                    self.outside.log.line(note.text(Language::English));
                }
                self.outside.log.line("done");
                self.code = 0;
                self.page = Page::Done(kind, notes);
            }
            Err(error) => self.fail(error),
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::{
        install::tests::{Desk, version_1},
        package::tests::package,
        system::tests::Pretended,
    };
    use std::{error::Error, time::Duration};

    /// A session on a desk, with the version that its Setup carries.
    pub(crate) fn session(
        desk: &Desk,
        words: &[&str],
        version: Option<&str>,
    ) -> Result<Session, Box<dyn Error>> {
        let arguments = Arguments::read(words.iter().map(|w| (*w).into()))?;
        let package = match version {
            Some("1.0.0") => Some(version_1()?),
            Some(version) => Some(package(version, &[(EDITOR, b"other editor")])?),
            None => None,
        };
        Ok(Session::new(
            &arguments,
            Outside {
                system: desk.system.clone(),
                places: desk.places.clone(),
                package: Ok(package),
                setup: desk.setup.clone(),
                refusal: None,
                notify: Arc::new(|| ()),
                log: Log::default(),
            },
        ))
    }

    /// Work that never ends by itself, for the pages that show it.
    pub(crate) fn busy(session: &mut Session, kind: Kind) -> Arc<Progress> {
        let progress = Arc::new(Progress::default());
        session.page = Page::Working(kind);
        session.task = Some(Task {
            kind,
            folder: session.folder.clone(),
        });
        session.work = Some(Work {
            progress: progress.clone(),
            result: channel().1,
        });
        progress
    }

    /// Wait for the end of the work.
    pub(crate) fn finish(session: &mut Session) {
        for _ in 0..1000 {
            session.poll();
            if session.progress().is_none() {
                return;
            }
            thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn a_new_computer_installs_and_the_next_setup_knows_it() -> Result<(), Box<dyn Error>> {
        let desk = Desk::new()?;
        let mut first = session(&desk, &["--language", "tr"], Some("1.0.0"))?;
        assert_eq!(first.language, Language::Turkish);
        assert!(matches!(first.page, Page::Install));
        assert!(first.desktop && !first.folder_menu);
        assert_eq!(first.folder, desk.folder);
        assert_eq!(first.code(), 3, "closing now changes nothing");
        first.desktop = false;
        first.install(Kind::Install);
        assert!(matches!(first.page, Page::Working(Kind::Install)));
        finish(&mut first);
        assert!(matches!(&first.page, Page::Done(Kind::Install, n) if n.is_empty()));
        assert_eq!(first.code(), 0);
        assert!(first.editor().is_some_and(|e| e.is_file()));

        // The same version repairs, a newer one updates and keeps the choices of the user.
        let same = session(&desk, &[], Some("1.0.0"))?;
        assert!(matches!(same.page, Page::Maintain));
        let mut newer = session(&desk, &[], Some("2.0.0"))?;
        assert!(matches!(newer.page, Page::Update));
        assert!(!newer.desktop);
        newer.install(Kind::Update);
        finish(&mut newer);
        assert!(matches!(newer.page, Page::Done(Kind::Update, _)));
        assert_eq!(desk.link(&desk.places.desktop), None);
        let older = session(&desk, &[], Some("1.0.0"))?;
        assert!(matches!(&older.page, Page::Problem(SetupError::Newer(_))));
        assert_eq!(older.code(), 6);
        Ok(())
    }

    #[test]
    fn an_unusable_folder_is_explained_and_starts_nothing() -> Result<(), Box<dyn Error>> {
        let desk = Desk::new()?;
        let mut session = session(&desk, &[], Some("1.0.0"))?;
        session.choose(&desk.places.data());
        assert!(session.folder_problem.is_some());
        assert_eq!(session.folder, desk.folder, "the last good folder stays");
        session.choose(&desk.places.local.join("Oyun Motoru"));
        assert!(session.folder_problem.is_none());
        // Somebody puts a file there while the page is open.
        let folder = desk.places.local.join("Oyun Motoru");
        fs::create_dir_all(folder.join("REngine"))?;
        fs::write(folder.join("REngine").join("a.txt"), "x")?;
        fs::write(folder.join("a.txt"), "x")?;
        session.install(Kind::Install);
        assert!(session.folder_problem.is_some());
        assert!(matches!(session.page, Page::Install));
        Ok(())
    }

    #[test]
    fn personal_data_needs_two_answers() -> Result<(), Box<dyn Error>> {
        let desk = Desk::new()?;
        desk.install(&version_1()?)?;
        let project = desk.places.projects().join("Araba");
        fs::create_dir_all(&project)?;
        fs::write(project.join("scene.json"), "{}")?;
        let mut session = session(&desk, &["--uninstall"], None)?;
        assert!(matches!(session.page, Page::Remove));
        assert!(
            !session.settings && !session.projects,
            "nothing is chosen at first"
        );
        assert_eq!(session.listed, std::slice::from_ref(&project));
        assert!(!session.has_settings, "only projects are there");
        session.projects = true;
        session.remove(false);
        assert!(matches!(session.page, Page::Confirm));
        assert!(project.exists());
        assert_eq!(session.back(), None);
        assert!(matches!(session.page, Page::Remove));
        session.remove(false);
        session.remove(true);
        finish(&mut session);
        assert!(matches!(&session.page, Page::Done(Kind::Remove, n) if n.is_empty()));
        assert!(!project.exists());
        assert!(!desk.folder.exists());
        assert_eq!(session.back(), Some(Action::Close));
        Ok(())
    }

    #[test]
    fn a_problem_can_be_solved_and_tried_again() -> Result<(), Box<dyn Error>> {
        let desk = Desk::new()?;
        desk.system.state().answers.insert("--check", 11);
        let mut session = session(&desk, &[], Some("1.0.0"))?;
        assert!(!session.can_retry());
        session.install(Kind::Install);
        finish(&mut session);
        assert!(matches!(&session.page, Page::Problem(SetupError::Graphics)));
        assert_eq!(session.code(), 4);
        assert!(session.can_retry());
        session.retry(true);
        finish(&mut session);
        assert!(matches!(session.page, Page::Done(Kind::Install, _)));
        assert_eq!(session.code(), 0);
        Ok(())
    }

    #[test]
    fn a_setup_without_a_program_can_only_remove() -> Result<(), Box<dyn Error>> {
        let desk = Desk::new()?;
        let empty = session(&desk, &[], None)?;
        assert!(matches!(&empty.page, Page::Problem(SetupError::Empty)));
        let missing = session(&desk, &["--uninstall"], None)?;
        assert!(matches!(&missing.page, Page::Problem(SetupError::Missing)));
        desk.install(&version_1()?)?;
        let mut installed = session(&desk, &[], None)?;
        assert!(matches!(installed.page, Page::Maintain));
        assert_eq!(installed.offered(), None);
        installed.removal();
        assert!(matches!(installed.page, Page::Remove));
        assert_eq!(installed.back(), None);
        assert!(matches!(installed.page, Page::Maintain));
        assert_eq!(installed.back(), Some(Action::Close));
        Ok(())
    }

    #[test]
    fn a_trial_never_offers_real_data() -> Result<(), Box<dyn Error>> {
        let mut desk = Desk::new()?;
        let project = desk.places.projects().join("Araba");
        fs::create_dir_all(&project)?;
        fs::write(project.join("scene.json"), "{}")?;
        desk.places.redirected = false;
        desk.product = Product::new("REngine-Deneme").unwrap_or_default();
        desk.folder = desk.places.suggestion(&desk.product);
        desk.install(&version_1()?)?;
        let words = ["--product", "REngine-Deneme", "--uninstall"];
        let quiet = session(&desk, &words, None)?;
        assert!(matches!(quiet.page, Page::Remove));
        assert_eq!(quiet.listed, [] as [PathBuf; 0]);
        assert!(!quiet.has_settings);
        // Asking for it anyway stops everything.
        let words = [&words[..], &["--delete-projects"]].concat();
        let refused = session(&desk, &words, None)?;
        assert!(matches!(
            &refused.page,
            Page::Problem(SetupError::Argument(_))
        ));
        assert_eq!(refused.code(), 2);
        Ok(())
    }

    #[test]
    fn the_pretended_windows_can_be_shared() {
        fn shared<T: Send + Sync>() {}
        shared::<Pretended>();
        shared::<Package>();
    }
}
