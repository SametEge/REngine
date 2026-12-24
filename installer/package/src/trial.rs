//! The whole life of the finished Setup on this computer: install, repair, update and remove.
//!
//! No window opens. The trial has its own product name, a temporary program folder and its own
//! profile, so it never meets a REngine that is installed here. For a moment its entry, its
//! shortcuts and its line in the menu of folders are really there, because only Windows can show
//! that they work. They disappear at the end, also after a failure.

use std::{
    collections::{BTreeMap, BTreeSet},
    env,
    ffi::OsStr,
    fs, io,
    os::windows::{fs::OpenOptionsExt, process::CommandExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant, UNIX_EPOCH},
};

use rengine_setup::{
    files,
    package::{FOLDER, Manifest},
    places::Places,
    system::{EDITOR, Product, SETUP, System},
    windows::{Windows, places},
};
use tempfile::TempDir;
use windows_registry::CURRENT_USER;

use crate::{archive, error::PackageError, programs::Program, say};

const NAME: &str = "REngine-Deneme";
const APPS: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";
const MENU: &str = r"Software\Classes\Directory\shell";
/// The list that Setup writes beside the program.
const RECORD: &str = "setup.json";
/// A file of the user inside the program folder.
const OWN: &str = "notlarım.txt";
/// Setup deletes its own file after its end.
const PATIENCE: Duration = Duration::from_secs(20);

/// The finished files of one version.
pub struct Edition<'a> {
    /// Setup.
    pub setup: &'a Path,
    /// What it carries.
    pub manifest: &'a Manifest,
}

/// Wait for what Setup still does after its end.
fn soon(mut done: impl FnMut() -> bool) -> bool {
    let start = Instant::now();
    loop {
        if done() {
            return true;
        }
        if start.elapsed() > PATIENCE {
            return false;
        }
        thread::sleep(Duration::from_millis(100));
    }
}

fn wrong(what: impl Into<String>) -> PackageError {
    PackageError::Trial(what.into())
}

fn words<'a>(words: &[&'a str]) -> Vec<&'a OsStr> {
    words.iter().map(|word| OsStr::new(*word)).collect()
}

/// Shortcut of the trial in the Start menu, then the one on the desktop.
fn links(places: &Places) -> Vec<PathBuf> {
    let link = |folder: &PathBuf| folder.join(format!("{NAME}.lnk"));
    [&places.menu, &places.desktop]
        .into_iter()
        .flatten()
        .map(link)
        .collect()
}

/// Try both editions and the portable archive. The second edition has a higher version.
pub fn run(
    first: &Edition<'_>,
    second: &Edition<'_>,
    portable: &Path,
    programs: &[&Program],
    output: &Path,
) -> Result<(), PackageError> {
    let real = places();
    let before = around(&real)?;
    let trial = Trial::new(&real)?;
    let root = trial.root.path().to_path_buf();
    trial.life(first, second, programs, output)?;
    trial.portable(portable, first.manifest, programs)?;
    drop(trial);
    if root.exists() {
        return Err(wrong(format!("{} is left behind", root.display())));
    }
    let after = around(&real)?;
    let names: BTreeSet<_> = before.keys().chain(after.keys()).collect();
    let changed = names
        .into_iter()
        .filter(|name| before.get(*name) != after.get(*name));
    let changed: Vec<_> = changed.map(String::as_str).collect();
    if !changed.is_empty() {
        return Err(wrong(format!(
            "this changed outside of the trial, perhaps by another program: {}",
            changed.join(", ")
        )));
    }
    say(
        "trial",
        &format!("{} things of this user are as before", before.len()),
    );
    Ok(())
}

/// Names and states of what the trial could change by mistake: apps, menu entries, shortcuts and
/// the real profile of REngine. No content is read.
fn around(real: &Places) -> Result<BTreeMap<String, String>, PackageError> {
    let mut all = BTreeMap::new();
    for path in [APPS, MENU] {
        // A user without own entries has no such key.
        let keys = CURRENT_USER
            .open(path)
            .and_then(|key| Ok(key.keys()?.collect::<Vec<_>>()));
        for name in keys.unwrap_or_default() {
            all.insert(format!(r"{path}\{name}"), String::new());
        }
    }
    for folder in [&real.menu, &real.desktop].into_iter().flatten() {
        for entry in fs::read_dir(folder)
            .map_err(PackageError::file(folder))?
            .flatten()
        {
            all.insert(entry.path().display().to_string(), String::new());
        }
    }
    let data = real.data();
    if data.is_dir() {
        for name in archive::names(&data)? {
            let place = data.join(name);
            // A file of a running editor may disappear in between.
            let Ok(facts) = place.metadata() else {
                continue;
            };
            let time = facts
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok());
            all.insert(
                place.display().to_string(),
                format!("{} {time:?}", facts.len()),
            );
        }
    }
    Ok(all)
}

/// A person with a download, an own profile and the real Start menu.
struct Trial {
    product: Product,
    places: Places,
    /// `%TEMP%` of every program in the trial. It has to be empty at the end.
    temporary: PathBuf,
    root: TempDir,
}

impl Drop for Trial {
    fn drop(&mut self) {
        // Nothing of the trial may stay after a failure. Its name was free at the start, so all of
        // this belongs to it.
        let _ = Windows.remove_entry(&self.product);
        let _ = Windows.remove_folder_menu(&self.product);
        for link in links(&self.places) {
            let _ = fs::remove_file(link);
        }
        // A virus scanner may still read a program in here.
        let root = self.root.path();
        soon(|| fs::remove_dir_all(root).is_ok() || !root.exists());
    }
}

impl Trial {
    fn new(real: &Places) -> Result<Self, PackageError> {
        let product = Product::new(NAME).filter(|p| !p.real());
        let product = product.ok_or_else(|| wrong("the trial needs its own name"))?;
        // From here on the trial removes everything with its name. So nothing may be there yet.
        let here = links(real).iter().any(|link| link.exists())
            || !Windows.entry(&product).is_ok_and(|e| e.is_none())
            || !Windows.folder_menu(&product).is_ok_and(|p| p.is_none());
        if here {
            return Err(wrong(format!("{NAME} is already here. Remove it first")));
        }
        // A name with a space and letters of another alphabet, as people have them. Windows often
        // gives the folder around it with a short name, but Setup stores the long one.
        let around = files::usual(&env::temp_dir());
        let root = tempfile::Builder::new()
            .prefix("REngine denemesi ığüşöç ")
            .tempdir_in(&around)
            .map_err(PackageError::file(&around))?;
        let this = Self {
            product,
            places: Places {
                local: root.path().join("Local"),
                redirected: true,
                ..real.clone()
            },
            temporary: root.path().join("Temp"),
            root,
        };
        for folder in [&this.places.local, &this.temporary] {
            fs::create_dir(folder).map_err(PackageError::file(folder))?;
        }
        Ok(this)
    }

    /// The program, but with the folders of the trial.
    fn command(&self, program: &Path) -> Command {
        let mut command = Command::new(program);
        command
            .env("LOCALAPPDATA", &self.places.local)
            .env("TEMP", &self.temporary)
            .env("TMP", &self.temporary)
            .env("RENGINE_QUIET", "1")
            .current_dir(self.root.path());
        command
    }

    /// Run Setup without a window and compare its exit code.
    fn setup(
        &self,
        what: &str,
        setup: &Path,
        words: &[&OsStr],
        expected: i32,
    ) -> Result<(), PackageError> {
        let log = self.root.path().join("kurulum.log");
        let mut command = self.command(setup);
        command
            .args(["--quiet", "--product", NAME, "--log"])
            .arg(&log)
            .args(words);
        self.compare(what, command, &log, expected)
    }

    fn compare(
        &self,
        what: &str,
        mut command: Command,
        log: &Path,
        expected: i32,
    ) -> Result<(), PackageError> {
        let start = Instant::now();
        // The log has the reason of every end.
        let status = command
            .stderr(Stdio::null())
            .status()
            .map_err(|e| PackageError::Start(what.into(), e))?;
        if status.code() != Some(expected) {
            let log = fs::read_to_string(log).unwrap_or_default();
            return Err(wrong(format!(
                "{what} ends with {status} instead of {expected}\n{log}"
            )));
        }
        let seconds = start.elapsed().as_secs_f32();
        say(
            "trial",
            &format!("{what}, exit code {expected} after {seconds:.1} s"),
        );
        Ok(())
    }

    /// Everything that belongs to an installed program is there and works, and nothing else.
    fn installed(
        &self,
        folder: &Path,
        edition: &Edition<'_>,
        programs: &[&Program],
        extra: &[&str],
    ) -> Result<(), PackageError> {
        let version = &edition.manifest.version;
        let mut expected = edition.manifest.files.clone();
        expected.push(files::describe(edition.setup, SETUP)?);
        for file in &expected {
            let place = folder.join(&file.path);
            if files::describe(&place, &file.path)? != *file {
                return Err(wrong(format!("{} is another file", file.path)));
            }
            // The mark of a download would make Windows warn at every start.
            let mut mark = place.into_os_string();
            mark.push(":Zone.Identifier");
            if fs::File::open(mark).is_ok() {
                return Err(wrong(format!("{} is marked as a download", file.path)));
            }
        }
        let expected = expected.iter().map(|f| f.path.as_str());
        let mut expected: Vec<_> = expected
            .chain([RECORD])
            .chain(extra.iter().copied())
            .collect();
        expected.sort_unstable();
        let found = archive::names(folder)?;
        if !found.iter().map(String::as_str).eq(expected) {
            return Err(wrong(format!("other files than expected: {found:?}")));
        }
        let editor = folder.join(EDITOR);
        let entry = Windows
            .entry(&self.product)
            .map_err(PackageError::file(APPS))?;
        if !entry.is_some_and(|e| e.version.as_ref() == Some(version) && e.folder == *folder) {
            return Err(wrong("the entry in the list of apps is wrong"));
        }
        for link in links(&self.places) {
            if Windows.shortcut(&link).as_deref() != Some(&editor) {
                return Err(wrong(format!(
                    "{} does not open the editor",
                    link.display()
                )));
            }
        }
        let menu = Windows
            .folder_menu(&self.product)
            .map_err(PackageError::file(MENU))?;
        if menu.as_deref() != Some(&editor) {
            return Err(wrong("the menu of folders does not open the editor"));
        }
        for program in programs {
            program.check(&folder.join(program.file()), env!("CARGO_PKG_VERSION"))?;
        }
        Ok(())
    }

    /// Nothing of the program is left but these files.
    fn removed(&self, folder: &Path, left: &[&str]) -> Result<(), PackageError> {
        // A file may disappear between two looks, so a failed look counts as none.
        let look = |folder: &Path| archive::names(folder).unwrap_or_default();
        let gone = || {
            look(folder).iter().eq(left)
                && folder.exists() != left.is_empty()
                && look(&self.temporary).is_empty()
        };
        if !soon(gone) {
            let (files, temporary) = (look(folder), look(&self.temporary));
            return Err(wrong(format!("left behind: {files:?} and {temporary:?}")));
        }
        let entry = Windows
            .entry(&self.product)
            .map_err(PackageError::file(APPS))?;
        let menu = Windows
            .folder_menu(&self.product)
            .map_err(PackageError::file(MENU))?;
        if entry.is_some() || menu.is_some() || links(&self.places).iter().any(|l| l.exists()) {
            return Err(wrong("an entry or a shortcut is left behind"));
        }
        Ok(())
    }

    /// Settings, two projects and a file that REngine does not know.
    fn personal(&self) -> Result<(), PackageError> {
        for name in [
            "settings/user.json",
            "chat/a.json",
            "recent.json",
            "Projeler/Deneme Projesi/scene.json",
            "Projeler/Deneme Projesi/assets/a.glb",
            "Projeler/Kristal Avı/scene.json",
            OWN,
        ] {
            let place = self.places.data().join(name);
            let folder = place.parent().unwrap_or(&place);
            fs::create_dir_all(folder).map_err(PackageError::file(folder))?;
            fs::write(&place, name).map_err(PackageError::file(&place))?;
        }
        Ok(())
    }

    /// Names and contents of the profile of the trial.
    fn profile(&self) -> Result<BTreeMap<String, String>, PackageError> {
        let data = self.places.data();
        if !data.exists() {
            return Ok(BTreeMap::new());
        }
        let read = |name: String| {
            let place = data.join(&name);
            let text = fs::read_to_string(&place).map_err(PackageError::file(&place))?;
            Ok((name, text))
        };
        archive::names(&data)?.into_iter().map(read).collect()
    }

    fn life(
        &self,
        first: &Edition<'_>,
        second: &Edition<'_>,
        programs: &[&Program],
        output: &Path,
    ) -> Result<(), PackageError> {
        let folder = self.places.suggestion(&self.product);
        let data = self.places.data();
        let download = self.download(first)?;

        self.setup("an unknown argument", &download, &words(&["--silent"]), 2)?;
        let inside = [OsStr::new("--folder"), data.as_os_str()];
        self.setup("a folder with personal data", &download, &inside, 1)?;
        self.setup(
            "a removal of nothing",
            &download,
            &words(&["--uninstall"]),
            1,
        )?;
        self.removed(&folder, &[])?;
        if data.exists() {
            return Err(wrong("a refused run created a folder"));
        }

        let wishes = words(&["--language", "tr", "--desktop-shortcut", "--folder-menu"]);
        self.setup("installed", &download, &wishes, 0)?;
        self.installed(&folder, first, programs, &[])?;
        self.graphics(&folder.join(EDITOR))?;
        if data.exists() {
            return Err(wrong("the installation created a profile"));
        }

        // The kept copy repairs without the download. A file of the user stays.
        let kept = folder.join(SETUP);
        let own = folder.join(OWN);
        fs::write(&own, "mine").map_err(PackageError::file(&own))?;
        let damaged = folder.join(&first.manifest.files[0].path);
        fs::write(&damaged, "damaged").map_err(PackageError::file(&damaged))?;
        let editor = folder.join(EDITOR);
        fs::remove_file(&editor).map_err(PackageError::file(&editor))?;
        self.setup("repaired", &kept, &[], 0)?;
        self.installed(&folder, first, programs, &[OWN])?;

        // Windows opens a running program like this, and nobody can write to it.
        let newer = self.download(second)?;
        let open = fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&editor);
        let open = open.map_err(PackageError::file(&editor))?;
        self.setup("an update of an open program", &newer, &[], 5)?;
        self.setup(
            "a removal of an open program",
            &kept,
            &words(&["--uninstall"]),
            5,
        )?;
        drop(open);
        let lock = self.temporary.join(format!("{NAME}-setup.lock"));
        let other = fs::File::options()
            .write(true)
            .create_new(true)
            .share_mode(0)
            .open(&lock);
        let other = other.map_err(PackageError::file(&lock))?;
        self.setup("a second Setup at the same time", &newer, &[], 5)?;
        drop(other);
        fs::remove_file(&lock).map_err(PackageError::file(&lock))?;
        self.installed(&folder, first, programs, &[OWN])?;

        self.setup("updated", &newer, &[], 0)?;
        self.installed(&folder, second, programs, &[OWN])?;
        self.setup("an older version", &download, &[], 6)?;
        self.installed(&folder, second, programs, &[OWN])?;

        // Exactly the command that Windows runs for "Uninstall".
        self.personal()?;
        let before = self.profile()?;
        let command = self.stored("QuietUninstallString")?;
        self.compare("removed", command, &self.root.path().join("kurulum.log"), 0)?;
        self.removed(&folder, &[OWN])?;
        if self.profile()? != before {
            return Err(wrong("the removal changed settings or projects"));
        }
        fs::remove_dir_all(&folder).map_err(PackageError::file(&folder))?;

        // Another folder, on another drive when the workspace lies on one.
        let elsewhere = tempfile::Builder::new()
            .prefix("Oyun Motoru ")
            .tempdir_in(files::usual(output))
            .map_err(PackageError::file(output))?;
        let folder = elsewhere.path().join("Kurulum");
        let mut wishes = words(&["--desktop-shortcut", "--folder-menu", "--folder"]);
        wishes.push(folder.as_os_str());
        self.setup("installed in another folder", &newer, &wishes, 0)?;
        self.installed(&folder, second, programs, &[])?;
        let everything = words(&["--uninstall", "--delete-settings", "--delete-projects"]);
        self.setup(
            "removed with personal data",
            &folder.join(SETUP),
            &everything,
            0,
        )?;
        self.removed(&folder, &[])?;
        let left: Vec<_> = self.profile()?.into_keys().collect();
        if left != [OWN] {
            return Err(wrong(format!("other personal data is left: {left:?}")));
        }
        fs::remove_dir_all(&data).map_err(PackageError::file(&data))?;
        // Setup cannot leave a drive, so it ends beside its folder. That has to disappear as well.
        let around = elsewhere.path();
        if !soon(|| fs::read_dir(around).is_ok_and(|mut files| files.next().is_none())) {
            return Err(wrong(format!("{} is not empty", around.display())));
        }
        elsewhere.close().map_err(PackageError::file(output))
    }

    /// A copy of Setup as a browser stores it.
    fn download(&self, edition: &Edition<'_>) -> Result<PathBuf, PackageError> {
        let folder = self.root.path().join("İndirilenler");
        fs::create_dir_all(&folder).map_err(PackageError::file(&folder))?;
        // Every release has the same name, so a browser numbers the second download.
        let mut place = folder.join(SETUP);
        if place.exists() {
            place = folder.join("REngine-Setup (1).exe");
        }
        fs::copy(edition.setup, &place).map_err(PackageError::file(&place))?;
        let mut mark = place.clone().into_os_string();
        mark.push(":Zone.Identifier");
        // Not every kind of drive can store the mark.
        let _ = fs::write(mark, "[ZoneTransfer]\r\nZoneId=3\r\n");
        Ok(place)
    }

    /// A command from the entry in the list of apps, exactly as it is stored.
    fn stored(&self, name: &str) -> Result<Command, PackageError> {
        let key = format!(r"{APPS}\{NAME}");
        let text = CURRENT_USER.open(&key).and_then(|key| key.get_string(name));
        let text = text.map_err(|e| PackageError::File(key.into(), io::Error::from(e)))?;
        let parts = text.strip_prefix('"').and_then(|t| t.split_once('"'));
        let (program, words) = parts.ok_or_else(|| wrong(format!("{name} is {text}")))?;
        let mut command = self.command(Path::new(program));
        command.raw_arg(words);
        Ok(command)
    }

    /// Ask the editor whether it can draw here. Every known answer is fine for a trial.
    fn graphics(&self, editor: &Path) -> Result<(), PackageError> {
        let output = self.command(editor).arg("--check").output();
        let output = output.map_err(|e| PackageError::Start(EDITOR.into(), e))?;
        let text = String::from_utf8_lossy(&output.stdout);
        match output.status.code() {
            Some(code @ (0 | 10 | 11 | 12)) => {
                say("trial", &format!("--check answers {code}: {}", text.trim()));
                Ok(())
            }
            _ => Err(wrong(format!("--check ends with {}", output.status))),
        }
    }

    /// Extract the portable archive with the tool of Windows and ask its programs.
    fn portable(
        &self,
        portable: &Path,
        manifest: &Manifest,
        programs: &[&Program],
    ) -> Result<(), PackageError> {
        let folder = self.root.path().join("Taşınabilir");
        fs::create_dir(&folder).map_err(PackageError::file(&folder))?;
        let windows = self.places.windows.clone().unwrap_or_default();
        let status = Command::new(windows.join("System32").join("tar.exe"))
            .arg("-xf")
            .arg(portable)
            .current_dir(&folder)
            .status()
            .map_err(|e| PackageError::Start("tar".into(), e))?;
        let folder = folder.join(FOLDER);
        let found = archive::names(&folder)?;
        if !status.success() || found.len() != manifest.files.len() {
            return Err(wrong(format!("the portable archive holds {found:?}")));
        }
        for file in &manifest.files {
            if files::describe(&folder.join(&file.path), &file.path)? != *file {
                return Err(wrong(format!(
                    "{} of the portable archive differs",
                    file.path
                )));
            }
        }
        for program in programs {
            program.check(&folder.join(program.file()), env!("CARGO_PKG_VERSION"))?;
        }
        self.graphics(&folder.join(EDITOR))?;
        if archive::names(&folder)? != found || self.places.data().exists() {
            return Err(wrong(
                "the portable program wrote files without being opened",
            ));
        }
        say("trial", &format!("portable archive, {} files", found.len()));
        Ok(())
    }
}
