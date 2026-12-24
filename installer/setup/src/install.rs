//! Install, update and repair. All three are the same work: put exactly the files of this package
//! into the folder.
//!
//! The new files are written beside the old ones and checked first. Then the files are exchanged,
//! and every failure takes the exchange back. A program that worked before still works after it.

use std::{
    ffi::OsString,
    fs::{self, File},
    path::{Path, PathBuf},
    time::Duration,
};

use crate::{
    error::{FolderProblem, Note, SetupError},
    files::{self, FileEntry, Moves, below, direct, in_use, overlaps, same, within},
    package::Package,
    places::{Places, RECORD, Record},
    progress::{Progress, Step},
    system::{Answer, EDITOR, Entry, Product, SETUP, System},
    text::Language,
};

/// Start of the names of the folders for unfinished work.
const STAGING: &str = ".setup-";
/// The editor answers within 20 seconds. The rest is for a virus scanner that sees it first.
const PATIENCE: Duration = Duration::from_secs(45);

/// Everything that one installation needs to know.
pub struct Install<'a> {
    /// Windows.
    pub system: &'a dyn System,
    /// Folders of the user.
    pub places: &'a Places,
    /// The files to install.
    pub package: &'a Package,
    /// The running Setup, which is copied into the folder.
    pub setup: &'a Path,
    /// Name of the product.
    pub product: &'a Product,
    /// The program folder.
    pub folder: &'a Path,
    /// Wish for a shortcut on the desktop.
    pub desktop: bool,
    /// Wish for an entry in the menu of folders.
    pub folder_menu: bool,
    /// Language of the shortcuts.
    pub language: Language,
    /// Install although the computer cannot draw the editor.
    pub insist: bool,
}

/// Refuse a folder where a program of ours can never be, whatever a damaged entry says.
pub(crate) fn guard(places: &Places, folder: &Path) -> Result<(), SetupError> {
    let windows = places.windows.as_ref();
    let problem = if !folder.is_absolute() || folder.file_name().is_none() {
        FolderProblem::Place
    } else if overlaps(folder, &places.data()) {
        FolderProblem::Data
    } else if windows.is_some_and(|w| within(folder, w) || within(w, folder)) {
        FolderProblem::Windows
    } else {
        return Ok(());
    };
    Err(SetupError::Folder(problem, folder.into()))
}

/// Room for all files in bytes, with the copy of Setup.
pub(crate) fn room(package: &Package, setup: &Path) -> u64 {
    package.size() + fs::metadata(setup).map_or(0, |m| m.len())
}

/// Folders with the unfinished work of a broken run.
pub(crate) fn unfinished(folder: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(folder) else {
        return vec![];
    };
    entries
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with(STAGING))
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| e.path())
        .collect()
}

/// Delete what a broken run left in the program folder.
pub(crate) fn sweep(folder: &Path) {
    for left in unfinished(folder) {
        let _ = fs::remove_dir_all(left);
    }
}

/// Install the package, or update or repair what is already in the folder.
pub fn install(job: &Install<'_>, progress: &Progress) -> Result<Vec<Note>, SetupError> {
    progress.at(Step::Preparing, 0.);
    guard(job.places, job.folder)?;
    let version = &job.package.manifest().version;
    let before = Record::read(job.folder).filter(|r| r.product == job.product.name());
    let entry = job.system.entry(job.product).map_err(SetupError::Entry)?;
    let known = before.as_ref().map(|r| &r.version).or_else(|| {
        let entry = entry.as_ref()?;
        entry
            .version
            .as_ref()
            .filter(|_| entry.folder == job.folder)
    });
    if let Some(newer) = known.filter(|v| *v > version) {
        return Err(SetupError::Newer(newer.clone()));
    }
    let created = files::create(job.folder)?;
    let result = exchange(job, before.as_ref(), entry.as_ref(), progress);
    if result.is_err() {
        for folder in created.iter().rev() {
            let _ = fs::remove_dir(folder);
        }
    }
    let mut notes = result.map_err(|e| match e {
        SetupError::Space(_) => SetupError::Space(room(job.package, job.setup)),
        other => other,
    })?;
    progress.at(Step::Registering, 0.5);
    links(job, &mut notes);
    progress.at(Step::Cleaning, 1.);
    Ok(notes)
}

/// Write the new files, check them and exchange them with the old ones.
fn exchange(
    job: &Install<'_>,
    before: Option<&Record>,
    entry: Option<&Entry>,
    progress: &Progress,
) -> Result<Vec<Note>, SetupError> {
    let folder = job.folder;
    // Nobody should wait for all the new files only to hear that the program is open.
    let held = |f: &&FileEntry| {
        below(folder, &f.path).is_some_and(|place| in_use(&place) && !same(&place, f))
    };
    let files = job.package.manifest().files.iter();
    let busy: Vec<_> = files.filter(held).map(|f| f.path.clone()).collect();
    if !busy.is_empty() {
        return Err(SetupError::InUse(busy));
    }
    sweep(folder);
    let staging = tempfile::Builder::new()
        .prefix(STAGING)
        .tempdir_in(folder)
        .map_err(|e| SetupError::file(folder, e))?;
    let new = staging.path().join("new");
    let old = staging.path().join("old");
    job.package.unpack(&new, progress)?;
    let mut list = job.package.manifest().files.clone();
    list.push(keep(job.setup, &new)?);
    let record = Record::new(job.product, job.package.manifest().version.clone(), list);
    record.write(&new)?;
    progress.check()?;

    progress.at(Step::Checking, 0.);
    let notes = graphics(job, &new.join(EDITOR), progress)?;
    progress.check()?;

    progress.at(Step::Files, 0.);
    // Files that are already right stay untouched, also the running Setup during a repair.
    let changed: Vec<_> = record
        .files
        .iter()
        .filter(|f| below(folder, &f.path).is_none_or(|place| !same(&place, f)))
        .map(|f| f.path.as_str())
        .collect();
    let obsolete = before
        .iter()
        .flat_map(|r| &r.files)
        .map(|f| f.path.as_str());
    let obsolete: Vec<_> = obsolete
        .filter(|name| {
            !record
                .files
                .iter()
                .any(|f| f.path.eq_ignore_ascii_case(name))
        })
        .collect();
    let touched = changed.iter().chain(&obsolete);
    let busy: Vec<_> = touched
        .clone()
        .filter(|name| below(folder, name).is_some_and(|place| in_use(&place)))
        .map(|name| (*name).to_owned())
        .collect();
    if !busy.is_empty() {
        return Err(SetupError::InUse(busy));
    }
    progress.commit()?;

    let mut moves = Moves::default();
    let result = touched
        .copied()
        .chain([RECORD])
        .try_for_each(|name| aside(&mut moves, folder, &old, name))
        .and_then(|()| {
            // The list comes last. Until then an interrupted run looks unfinished.
            changed
                .iter()
                .copied()
                .chain([RECORD])
                .try_for_each(|name| {
                    let (Some(from), Some(to)) = (below(&new, name), below(folder, name)) else {
                        return Err(SetupError::Damaged(name.into()));
                    };
                    if !direct(folder, &to) {
                        let error = std::io::ErrorKind::NotADirectory.into();
                        return Err(SetupError::File(to, error));
                    }
                    moves.step(&from, &to)
                })
        })
        .and_then(|()| {
            progress.at(Step::Registering, 0.);
            let new = Entry {
                version: Some(record.version.clone()),
                folder: folder.into(),
                size: record.size(),
            };
            job.system.write_entry(job.product, &new).map_err(|e| {
                // A half written entry is worse than the one before.
                let _ = match entry {
                    Some(entry) => job.system.write_entry(job.product, entry),
                    None => job.system.remove_entry(job.product),
                };
                SetupError::Entry(e)
            })
        });
    if let Err(error) = result {
        if moves.undo() {
            return Err(error);
        }
        return Err(SetupError::Half(Box::new(error), staging.keep()));
    }
    empty_folders(folder, obsolete.iter().copied());
    // A virus scanner may still hold a file. The next run deletes the rest.
    let _ = files::patiently(|| fs::remove_dir_all(staging.path()));
    Ok(notes)
}

/// Move an old file out of the way. A folder with its name is not ours and stays.
fn aside(moves: &mut Moves, folder: &Path, old: &Path, name: &str) -> Result<(), SetupError> {
    let (Some(from), Some(to)) = (below(folder, name), below(old, name)) else {
        return Ok(());
    };
    if from.symlink_metadata().is_ok_and(|m| m.is_file()) && direct(folder, &from) {
        moves.step(&from, &to)?;
    }
    Ok(())
}

/// Remove the folders of deleted files when nothing else is in them.
pub(crate) fn empty_folders<'a>(folder: &Path, names: impl Iterator<Item = &'a str>) {
    for place in names.filter_map(|name| below(folder, name)) {
        for parent in place.ancestors().skip(1).take_while(|p| *p != folder) {
            // Removing a link would succeed whatever its place holds.
            if parent.is_symlink() || fs::remove_dir(parent).is_err() {
                break;
            }
        }
    }
}

/// Copy the running Setup beside the program.
fn keep(setup: &Path, folder: &Path) -> Result<FileEntry, SetupError> {
    let unreadable = |e| SetupError::file(setup, e);
    let place = folder.join(SETUP);
    let mut from = File::open(setup).map_err(unreadable)?;
    let mut to = File::create_new(&place).map_err(|e| SetupError::file(&place, e))?;
    let (size, sha256) = files::copy(&mut from, unreadable, &mut to, &place, |_| Ok(()))?;
    to.sync_all().map_err(|e| SetupError::file(&place, e))?;
    Ok(FileEntry {
        path: SETUP.into(),
        size,
        sha256,
    })
}

/// Ask the new editor whether this computer can draw it.
fn graphics(
    job: &Install<'_>,
    editor: &Path,
    progress: &Progress,
) -> Result<Vec<Note>, SetupError> {
    let question = [OsString::from("--check")];
    let wait = |time| time < PATIENCE && !progress.stopping();
    match job.system.ask(editor, &question, &wait) {
        Answer::Code(0) => Ok(vec![]),
        Answer::Code(10) => Ok(vec![Note::SlowGraphics]),
        Answer::Code(11) if !job.insist => Err(SetupError::Graphics),
        _ => Ok(vec![Note::UnknownGraphics]),
    }
}

/// Whether a shortcut may be written: it is new, it is ours, or its program is gone.
fn ours(system: &dyn System, link: &Path, folder: &Path) -> bool {
    !link.exists()
        || system
            .shortcut(link)
            .is_none_or(|target| within(&target, folder) || !target.exists())
}

/// Shortcuts and the menu of folders. The program works without them, so a failure is a note.
fn links(job: &Install<'_>, notes: &mut Vec<Note>) {
    let system = job.system;
    let program = job.folder.join(EDITOR);
    let text = job
        .language
        .pick("Make games without writing code", "Kod yazmadan oyun yap");
    let write = |folder: &Path| {
        let link = folder.join(job.product.link());
        ours(system, &link, job.folder) && system.write_shortcut(&link, &program, text).is_ok()
    };
    if !job.places.menu.as_deref().is_some_and(write) {
        notes.push(Note::StartMenu);
    }
    if job.desktop {
        if !job.places.desktop.as_deref().is_some_and(write) {
            notes.push(Note::Desktop);
        }
    } else if let Some(desktop) = &job.places.desktop {
        unlink(system, &desktop.join(job.product.link()), job.folder);
    }
    if job.folder_menu {
        let name = job.product.name();
        let text = match job.language {
            Language::English => format!("Open with {name}"),
            Language::Turkish => format!("{name} ile aç"),
        };
        if system
            .write_folder_menu(job.product, &program, &text)
            .is_err()
        {
            notes.push(Note::FolderMenu);
        }
    } else if ours_in_menu(system, job.product, job.folder) {
        let _ = system.remove_folder_menu(job.product);
    }
}

/// Whether the entry in the menu of folders opens a program of this folder.
pub(crate) fn ours_in_menu(system: &dyn System, product: &Product, folder: &Path) -> bool {
    let program = system.folder_menu(product).ok().flatten();
    program.is_some_and(|p| within(&p, folder))
}

/// Delete a shortcut that opens a program of this folder.
pub(crate) fn unlink(system: &dyn System, link: &Path, folder: &Path) {
    if system.shortcut(link).is_some_and(|t| within(&t, folder)) {
        let _ = files::delete(link);
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::{
        package::tests::package,
        places::{find, tests::places},
        system::tests::Pretended,
    };
    use std::{error::Error, sync::Arc};
    use tempfile::TempDir;

    /// A user with a downloaded Setup and a pretended Windows.
    pub(crate) struct Desk {
        pub(crate) system: Arc<Pretended>,
        pub(crate) places: Places,
        pub(crate) product: Product,
        pub(crate) setup: PathBuf,
        pub(crate) folder: PathBuf,
        _root: TempDir,
    }

    impl Desk {
        pub(crate) fn new() -> Result<Self, Box<dyn Error>> {
            let root = tempfile::tempdir()?;
            let places = places(root.path())?;
            let product = Product::default();
            let setup = places
                .local
                .join("İndirilenler")
                .join("REngine-0.1.0-Setup.exe");
            fs::create_dir_all(setup.parent().unwrap_or(&setup))?;
            fs::write(&setup, "setup 1")?;
            Ok(Self {
                system: Arc::default(),
                folder: places.suggestion(&product),
                places,
                product,
                setup,
                _root: root,
            })
        }

        pub(crate) fn job<'a>(&'a self, package: &'a Package) -> Install<'a> {
            Install {
                system: &*self.system,
                places: &self.places,
                package,
                setup: &self.setup,
                product: &self.product,
                folder: &self.folder,
                desktop: true,
                folder_menu: false,
                language: Language::Turkish,
                insist: false,
            }
        }

        pub(crate) fn install(&self, package: &Package) -> Result<Vec<Note>, SetupError> {
            install(&self.job(package), &Progress::default())
        }

        /// Names and contents of the program folder.
        pub(crate) fn files(&self) -> Result<Vec<(String, String)>, Box<dyn Error>> {
            fn walk(
                folder: &Path,
                start: &str,
                into: &mut Vec<(String, String)>,
            ) -> std::io::Result<()> {
                for entry in fs::read_dir(folder)? {
                    let path = entry?.path();
                    let name = path.file_name().unwrap_or_default().to_string_lossy();
                    let name = format!("{start}{name}");
                    if path.is_dir() {
                        into.push((format!("{name}/"), String::new()));
                        walk(&path, &format!("{name}/"), into)?;
                    } else {
                        into.push((name, fs::read_to_string(&path)?));
                    }
                }
                Ok(())
            }
            let mut files = vec![];
            walk(&self.folder, "", &mut files)?;
            files.retain(|(name, _)| name != RECORD);
            files.sort();
            Ok(files)
        }

        pub(crate) fn link(&self, folder: &Option<PathBuf>) -> Option<PathBuf> {
            let folder = folder.as_ref()?;
            self.system.shortcut(&folder.join(self.product.link()))
        }
    }

    pub(crate) fn version_1() -> Result<Package, Box<dyn Error>> {
        package(
            "1.0.0",
            &[
                ("rengine_editor.exe", b"editor 1"),
                ("rengine_player.exe", b"player"),
                ("old/only once.txt", b"gone soon"),
                ("licenses/a.txt", b"text"),
            ],
        )
    }

    fn version_2() -> Result<Package, Box<dyn Error>> {
        package(
            "1.1.0",
            &[
                ("rengine_editor.exe", b"editor 2"),
                ("rengine_player.exe", b"player"),
                ("rengine_mcp.exe", b"mcp"),
                ("licenses/a.txt", b"text"),
            ],
        )
    }

    fn named(files: &[(&str, &str)]) -> Vec<(String, String)> {
        let mut files: Vec<_> = files
            .iter()
            .map(|(name, text)| ((*name).to_owned(), (*text).to_owned()))
            .collect();
        files.sort();
        files
    }

    const FIRST: [(&str, &str); 7] = [
        ("rengine_editor.exe", "editor 1"),
        ("rengine_player.exe", "player"),
        ("old/", ""),
        ("old/only once.txt", "gone soon"),
        ("licenses/", ""),
        ("licenses/a.txt", "text"),
        (SETUP, "setup 1"),
    ];

    #[test]
    fn a_new_program_gets_its_files_its_entry_and_its_shortcuts() -> Result<(), Box<dyn Error>> {
        let desk = Desk::new()?;
        assert_eq!(desk.install(&version_1()?)?, []);
        assert_eq!(desk.files()?, named(&FIRST));
        let editor = desk.folder.join(EDITOR);
        assert_eq!(desk.link(&desk.places.menu), Some(editor.clone()));
        assert_eq!(desk.link(&desk.places.desktop), Some(editor));
        assert_eq!(desk.system.folder_menu(&desk.product)?, None);
        let entry = desk.system.entry(&desk.product)?;
        let size = 8 + 6 + 9 + 4 + 7;
        assert_eq!(
            entry.map(|e| (e.version, e.folder, e.size)),
            Some((Some("1.0.0".parse()?), desk.folder.clone(), size))
        );
        // The check runs before the program is in its place.
        let asked = desk.system.state().asked.clone();
        assert_eq!(asked.len(), 1);
        assert_eq!(asked[0].1, ["--check"]);
        assert_ne!(asked[0].0, desk.folder.join(EDITOR));
        let found = find(&*desk.system, &desk.places, &desk.product, &desk.setup);
        assert!(found.is_some_and(|i| i.desktop && !i.folder_menu));
        Ok(())
    }

    #[test]
    fn an_update_exchanges_changed_files_and_removes_old_ones() -> Result<(), Box<dyn Error>> {
        let desk = Desk::new()?;
        desk.install(&version_1()?)?;
        fs::write(desk.folder.join("notlarım.txt"), "mine")?;
        fs::write(&desk.setup, "setup 2")?;
        let package = version_2()?;
        let mut job = desk.job(&package);
        job.desktop = false;
        job.folder_menu = true;
        assert_eq!(install(&job, &Progress::default())?, []);
        assert_eq!(
            desk.files()?,
            named(&[
                ("rengine_editor.exe", "editor 2"),
                ("rengine_player.exe", "player"),
                ("rengine_mcp.exe", "mcp"),
                ("licenses/", ""),
                ("licenses/a.txt", "text"),
                ("notlarım.txt", "mine"),
                (SETUP, "setup 2"),
            ])
        );
        assert_eq!(desk.link(&desk.places.desktop), None, "no longer wanted");
        let menu = desk.system.folder_menu(&desk.product)?;
        assert_eq!(menu, Some(desk.folder.join(EDITOR)));

        // An older Setup changes nothing any more.
        let before = desk.files()?;
        let result = desk.install(&version_1()?);
        assert!(matches!(result, Err(SetupError::Newer(v)) if v == "1.1.0".parse()?));
        assert_eq!(desk.files()?, before);
        Ok(())
    }

    #[test]
    fn a_repair_brings_back_missing_and_changed_files() -> Result<(), Box<dyn Error>> {
        let desk = Desk::new()?;
        desk.install(&version_1()?)?;
        fs::write(desk.folder.join("rengine_player.exe"), "broken")?;
        fs::remove_file(desk.folder.join(EDITOR))?;
        fs::remove_dir_all(desk.folder.join("licenses"))?;
        // The kept copy repairs its own folder.
        let package = version_1()?;
        let kept = desk.folder.join(SETUP);
        let mut job = desk.job(&package);
        job.setup = &kept;
        assert_eq!(install(&job, &Progress::default())?, []);
        assert_eq!(desk.files()?, named(&FIRST));
        // Without its list the folder is still known through the entry.
        fs::remove_file(desk.folder.join(RECORD))?;
        desk.install(&version_1()?)?;
        assert!(Record::read(&desk.folder).is_some());
        assert_eq!(desk.files()?, named(&FIRST));
        Ok(())
    }

    #[test]
    fn a_failure_takes_every_change_back() -> Result<(), Box<dyn Error>> {
        let desk = Desk::new()?;
        // The first installation leaves nothing behind.
        desk.system.state().refuse_entry = true;
        let result = desk.install(&version_1()?);
        assert!(matches!(result, Err(SetupError::Entry(_))));
        assert!(!desk.folder.exists());
        assert_eq!(desk.system.entry(&desk.product)?, None);
        assert_eq!(desk.link(&desk.places.menu), None);

        // A failed update leaves the version before it.
        desk.install(&version_1()?)?;
        let entry = desk.system.entry(&desk.product)?;
        let record = Record::read(&desk.folder);
        desk.system.state().refuse_entry = true;
        assert!(desk.install(&version_2()?).is_err());
        assert_eq!(desk.files()?, named(&FIRST));
        assert_eq!(desk.system.entry(&desk.product)?, entry);
        assert_eq!(Record::read(&desk.folder), record);

        // A folder with the name of a new file stops the exchange when the editor is already new.
        fs::create_dir_all(desk.folder.join("rengine_mcp.exe").join("x"))?;
        let before = desk.files()?;
        let result = desk.install(&version_2()?);
        assert!(matches!(result, Err(SetupError::File(..))), "{result:?}");
        assert_eq!(desk.files()?, before);
        assert_eq!(Record::read(&desk.folder), record);
        Ok(())
    }

    #[test]
    fn a_damaged_package_or_a_stop_changes_nothing() -> Result<(), Box<dyn Error>> {
        let desk = Desk::new()?;
        desk.install(&version_1()?)?;
        let package = version_2()?;
        let progress = Progress::default();
        assert!(progress.stop());
        let result = install(&desk.job(&package), &progress);
        assert!(matches!(result, Err(SetupError::Cancelled)));
        assert_eq!(desk.files()?, named(&FIRST));

        let mut manifest = package.manifest().clone();
        manifest.files[0].sha256 = "0".repeat(64);
        let result = desk.install(&Package::new(vec![], manifest)?);
        assert!(matches!(result, Err(SetupError::Damaged(_))));
        assert_eq!(desk.files()?, named(&FIRST));
        Ok(())
    }

    #[test]
    fn the_graphics_check_warns_or_stops() -> Result<(), Box<dyn Error>> {
        for (code, expected) in [
            (0, vec![]),
            (10, vec![Note::SlowGraphics]),
            (12, vec![Note::UnknownGraphics]),
            (-1_073_741_515, vec![Note::UnknownGraphics]),
        ] {
            let desk = Desk::new()?;
            desk.system.state().answers.insert("--check", code);
            assert_eq!(desk.install(&version_1()?)?, expected, "{code}");
        }
        let desk = Desk::new()?;
        desk.system.state().answers.insert("--check", 11);
        let package = version_1()?;
        let mut job = desk.job(&package);
        let result = install(&job, &Progress::default());
        assert!(matches!(result, Err(SetupError::Graphics)));
        assert!(!desk.folder.exists());
        job.insist = true;
        let notes = install(&job, &Progress::default())?;
        assert_eq!(notes, [Note::UnknownGraphics]);
        assert!(desk.folder.join(EDITOR).exists());
        Ok(())
    }

    #[test]
    fn shortcuts_of_other_programs_stay() -> Result<(), Box<dyn Error>> {
        let desk = Desk::new()?;
        let foreign = desk.places.local.join("başka.exe");
        fs::write(&foreign, "x")?;
        let desktop = desk.places.desktop.clone().unwrap_or_default();
        let link = desktop.join("REngine.lnk");
        desk.system.write_shortcut(&link, &foreign, "")?;
        assert_eq!(desk.install(&version_1()?)?, [Note::Desktop]);
        assert_eq!(desk.system.shortcut(&link), Some(foreign.clone()));
        // Not wanted does not mean deleted when it opens another program.
        let package = version_1()?;
        let mut job = desk.job(&package);
        job.desktop = false;
        install(&job, &Progress::default())?;
        assert!(link.exists());
        // A shortcut to a program that is gone is taken over.
        fs::remove_file(&foreign)?;
        assert_eq!(desk.install(&version_1()?)?, []);
        assert_eq!(desk.system.shortcut(&link), Some(desk.folder.join(EDITOR)));

        desk.system.state().refuse_links = true;
        let notes = desk.install(&version_1()?)?;
        assert_eq!(notes, [Note::StartMenu, Note::Desktop]);
        Ok(())
    }

    #[test]
    fn unfinished_work_of_a_broken_run_disappears() -> Result<(), Box<dyn Error>> {
        let desk = Desk::new()?;
        desk.install(&version_1()?)?;
        let broken = desk.folder.join(".setup-a1b2c3").join("old");
        fs::create_dir_all(&broken)?;
        fs::write(broken.join(EDITOR), "older")?;
        fs::write(desk.folder.join(".setup-notes.txt"), "mine")?;
        desk.install(&version_1()?)?;
        assert!(!broken.exists());
        assert!(desk.folder.join(".setup-notes.txt").exists());
        Ok(())
    }

    #[test]
    fn a_damaged_entry_never_leads_into_personal_data() -> Result<(), Box<dyn Error>> {
        let mut desk = Desk::new()?;
        for folder in [
            desk.places.data(),
            desk.places.projects(),
            desk.places.local.clone(),
            desk.places.windows.clone().unwrap_or_default(),
            PathBuf::from("REngine"),
        ] {
            desk.folder = folder.clone();
            let result = desk.install(&version_1()?);
            assert!(matches!(result, Err(SetupError::Folder(..))), "{folder:?}");
        }
        assert!(!desk.places.data().exists());
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn an_open_program_stops_an_update_before_it_starts() -> Result<(), Box<dyn Error>> {
        use std::os::windows::fs::OpenOptionsExt;
        let desk = Desk::new()?;
        desk.install(&version_1()?)?;
        let open = |name: &str| {
            fs::OpenOptions::new()
                .read(true)
                .share_mode(1)
                .open(desk.folder.join(name))
        };
        let editor = open(EDITOR)?;
        let result = desk.install(&version_2()?);
        assert!(matches!(result, Err(SetupError::InUse(names)) if names == [EDITOR]));
        assert_eq!(desk.files()?, named(&FIRST));
        let asked = desk.system.state().asked.len();
        assert_eq!(asked, 1, "the answer comes before the new files");
        drop(editor);
        // A program that does not change may stay open.
        let player = open("rengine_player.exe")?;
        assert_eq!(desk.install(&version_2()?)?, []);
        drop(player);
        Ok(())
    }
}
