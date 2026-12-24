//! The real Windows: registry, shortcuts, known folders and hidden programs.

use std::{
    env,
    ffi::{OsStr, OsString},
    fs::{File, OpenOptions},
    io,
    os::windows::{fs::OpenOptionsExt, process::CommandExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use known_folders::{KnownFolder, get_known_folder_path};
use lnks::{Shortcut, ShortcutBuilder};
use windows_registry::{CURRENT_USER, HSTRING, Key, LOCAL_MACHINE};

use crate::{
    error::SetupError,
    files::{SHARING_VIOLATION, overlaps},
    places::Places,
    system::{Answer, EDITOR, Entry, Product, SETUP, System},
};

/// Windows 10 version 1809, the oldest one that Microsoft still supports in some edition.
const OLDEST_BUILD: u32 = 17763;
/// No console window appears for the answers of the editor.
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// Read, write and delete.
const ACCESS: u32 = 0xC001_0000;
const DELETE_ON_CLOSE: u32 = 0x0400_0000;

/// The Windows of the present user. Nothing here needs an administrator.
pub struct Windows;

fn entry_key(product: &Product) -> String {
    let name = product.name();
    format!(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{name}")
}

fn menu_key(product: &Product) -> String {
    format!(r"Software\Classes\Directory\shell\{}", product.name())
}

/// Open a key of the user. A missing one is no error.
fn open(path: &str) -> io::Result<Option<Key>> {
    absent(CURRENT_USER.open(path).map_err(io::Error::from))
}

/// Remove a key of the user with everything in it. A missing one is no error.
fn remove(path: &str) -> io::Result<()> {
    absent(CURRENT_USER.remove_tree(path).map_err(io::Error::from)).map(drop)
}

fn absent<T>(result: io::Result<T>) -> io::Result<Option<T>> {
    match result {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        result => result.map(Some),
    }
}

/// A program in quotation marks and its arguments, as Windows stores commands.
fn command(program: &Path, arguments: impl AsRef<OsStr>) -> HSTRING {
    let mut text = OsString::from("\"");
    text.push(program);
    text.push("\"");
    text.push(arguments);
    text.into()
}

/// The program of a stored command.
fn program(command: &OsStr) -> Option<PathBuf> {
    let text = command.to_str()?.strip_prefix('"')?;
    Some(text.split_once('"')?.0.into())
}

impl System for Windows {
    fn entry(&self, product: &Product) -> io::Result<Option<Entry>> {
        let Some(key) = open(&entry_key(product))? else {
            return Ok(None);
        };
        let version = key.get_string("DisplayVersion").ok();
        let folder = key.get_hstring("InstallLocation").unwrap_or_default();
        Ok(Some(Entry {
            version: version.and_then(|v| v.parse().ok()),
            folder: folder.to_os_string().into(),
            size: key
                .get_u32("EstimatedSize")
                .map_or(0, |s| u64::from(s) << 10),
        }))
    }

    fn write_entry(&self, product: &Product, entry: &Entry) -> io::Result<()> {
        let setup = entry.folder.join(SETUP);
        let name = if product.real() {
            String::new()
        } else {
            format!(" --product {}", product.name())
        };
        let key = CURRENT_USER.create(entry_key(product))?;
        key.set_string("DisplayName", product.name())?;
        if let Some(version) = &entry.version {
            key.set_string("DisplayVersion", version.to_string())?;
        }
        key.set_string("Publisher", "Samet Ege")?;
        key.set_string("URLInfoAbout", env!("CARGO_PKG_REPOSITORY"))?;
        key.set_hstring("DisplayIcon", &entry.folder.join(EDITOR).as_path().into())?;
        key.set_hstring("InstallLocation", &entry.folder.as_path().into())?;
        let size = u32::try_from(entry.size.div_ceil(1 << 10)).unwrap_or(u32::MAX);
        key.set_u32("EstimatedSize", size)?;
        // The button "Change" of Windows opens the page with "Repair" and "Remove".
        key.set_hstring("ModifyPath", &command(&setup, &name))?;
        key.set_u32("NoRepair", 1)?;
        let remove = format!(" --uninstall{name}");
        key.set_hstring(
            "QuietUninstallString",
            &command(&setup, format!("{remove} --quiet")),
        )?;
        key.set_hstring("UninstallString", &command(&setup, remove))?;
        Ok(())
    }

    fn remove_entry(&self, product: &Product) -> io::Result<()> {
        remove(&entry_key(product))
    }

    fn folder_menu(&self, product: &Product) -> io::Result<Option<PathBuf>> {
        let key = open(&format!(r"{}\command", menu_key(product)))?;
        let text = key.and_then(|k| k.get_hstring("").ok());
        Ok(text.and_then(|t| program(&t.to_os_string())))
    }

    fn write_folder_menu(&self, product: &Product, program: &Path, text: &str) -> io::Result<()> {
        let key = CURRENT_USER.create(menu_key(product))?;
        key.set_string("", text)?;
        key.set_hstring("Icon", &program.into())?;
        let key = key.create("command")?;
        key.set_hstring("", &command(program, " \"%1\""))?;
        Ok(())
    }

    fn remove_folder_menu(&self, product: &Product) -> io::Result<()> {
        remove(&menu_key(product))
    }

    fn shortcut(&self, link: &Path) -> Option<PathBuf> {
        Shortcut::load(link).ok()?.target_path
    }

    fn write_shortcut(&self, link: &Path, program: &Path, text: &str) -> io::Result<()> {
        let shortcut = ShortcutBuilder::new(program).description(text).build();
        shortcut.save(link).map_err(io::Error::other)
    }

    fn ask(
        &self,
        program: &Path,
        arguments: &[OsString],
        wait: &dyn Fn(Duration) -> bool,
    ) -> Answer {
        let child = Command::new(program)
            .args(arguments)
            .env("RENGINE_QUIET", "1")
            .current_dir(env::temp_dir())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
        let Ok(mut child) = child else {
            return Answer::None;
        };
        let start = Instant::now();
        loop {
            match child.try_wait() {
                Ok(Some(status)) => return status.code().map_or(Answer::None, Answer::Code),
                Ok(None) if wait(start.elapsed()) => thread::sleep(Duration::from_millis(30)),
                _ => break,
            }
        }
        let _ = child.kill();
        let _ = child.wait();
        Answer::None
    }

    fn leave(&self, folder: &Path) -> io::Result<()> {
        self_replace::self_delete_outside_path(folder)
    }
}

/// Folders of the present user.
pub fn places() -> Places {
    let usual = get_known_folder_path(KnownFolder::LocalAppData);
    let named = env::var_os("LOCALAPPDATA").map(PathBuf::from);
    let local = named.filter(|p| p.is_absolute()).or_else(|| usual.clone());
    let mut places = Places {
        local: local.unwrap_or_default(),
        menu: get_known_folder_path(KnownFolder::Programs),
        desktop: get_known_folder_path(KnownFolder::Desktop),
        windows: get_known_folder_path(KnownFolder::Windows),
        redirected: false,
    };
    // Only a place that has nothing in common with the real data counts as another one.
    places.redirected = usual.is_some_and(|usual| {
        let real = Places {
            local: usual,
            ..Places::default()
        };
        !overlaps(&real.data(), &places.data())
    });
    places
}

/// Refuse a Windows on which the editor cannot run.
pub fn check_version() -> Result<(), SetupError> {
    let build = LOCAL_MACHINE
        .open(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion")
        .and_then(|key| key.get_string("CurrentBuildNumber"))
        .ok()
        .and_then(|build| build.parse().ok());
    match build {
        Some(build) if build < OLDEST_BUILD => Err(SetupError::Old(build)),
        // A computer that hides its version gets the benefit of the doubt.
        _ => Ok(()),
    }
}

/// Make sure that only one Setup changes a product. The file disappears with this process, also
/// after a crash.
pub fn enter(product: &Product) -> Result<File, SetupError> {
    let path = env::temp_dir().join(format!("{}-setup.lock", product.name()));
    OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .access_mode(ACCESS)
        .share_mode(0)
        .custom_flags(DELETE_ON_CLOSE)
        .open(&path)
        .map_err(|e| match e.raw_os_error() {
            Some(SHARING_VIOLATION) => SetupError::Busy,
            _ => SetupError::file(&path, e),
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::usual;
    use std::error::Error;

    fn shell() -> PathBuf {
        let windows = places().windows.unwrap_or_default();
        windows.join("System32").join("cmd.exe")
    }

    #[test]
    fn a_hidden_program_answers_with_its_exit_code() {
        let ask = |program: &Path, words: &[&str], wait: &dyn Fn(Duration) -> bool| {
            let words: Vec<_> = words.iter().map(OsString::from).collect();
            Windows.ask(program, &words, wait)
        };
        let forever = |_| true;
        assert_eq!(ask(&shell(), &["/c", "exit 7"], &forever), Answer::Code(7));
        let quiet = ["/c", "if %RENGINE_QUIET%==1 (exit 20)"];
        assert_eq!(ask(&shell(), &quiet, &forever), Answer::Code(20));
        assert_eq!(
            ask(Path::new("C:\\missing.exe"), &[], &forever),
            Answer::None
        );
        // A program that hangs is ended.
        let start = Instant::now();
        let short = |time| time < Duration::from_millis(300);
        let ping = shell().with_file_name("PING.EXE");
        assert_eq!(ask(&ping, &["-n", "30", "127.0.0.1"], &short), Answer::None);
        assert!(start.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn a_shortcut_with_turkish_names_keeps_its_program() -> Result<(), Box<dyn Error>> {
        let root = tempfile::tempdir()?;
        // The folder for temporary files often has a short name, and a shortcut keeps the long one.
        let folder = usual(root.path());
        let program = folder.join("Şehir & Köy").join("rengine_editor.exe");
        std::fs::create_dir_all(program.parent().unwrap_or(&program))?;
        std::fs::write(&program, "x")?;
        let link = folder.join("Kısayol ığüşöç.lnk");
        assert_eq!(Windows.shortcut(&link), None);
        Windows.write_shortcut(&link, &program, "Kod yazmadan oyun yap")?;
        assert_eq!(Windows.shortcut(&link), Some(program.clone()));
        // Replacing works, and the program may be gone.
        let other = folder.join("other.exe");
        Windows.write_shortcut(&link, &other, "")?;
        assert_eq!(Windows.shortcut(&link), Some(other));
        std::fs::write(&link, "no shortcut")?;
        assert_eq!(Windows.shortcut(&link), None);
        Ok(())
    }

    #[test]
    fn a_stored_command_names_its_program() {
        let path = Path::new(r"D:\Oyun Motoru\REngine-Setup.exe");
        let text = command(path, " --uninstall").to_os_string();
        assert_eq!(text, r#""D:\Oyun Motoru\REngine-Setup.exe" --uninstall"#);
        assert_eq!(program(&text), Some(path.into()));
        for damaged in ["", "\"", "\"C:\\a", "C:\\a.exe %1"] {
            assert_eq!(program(OsStr::new(damaged)), None, "{damaged}");
        }
    }

    #[test]
    fn only_one_setup_of_a_product_works_at_a_time() -> Result<(), Box<dyn Error>> {
        let name = format!("Test-{}", std::process::id());
        let product = Product::new(&name).ok_or("name")?;
        let other = Product::new(&format!("{name}-b")).ok_or("name")?;
        let first = enter(&product)?;
        assert!(matches!(enter(&product), Err(SetupError::Busy)));
        enter(&other)?;
        drop(first);
        enter(&product)?;
        assert!(!env::temp_dir().join(format!("{name}-setup.lock")).exists());
        Ok(())
    }

    #[test]
    fn this_windows_has_all_folders() -> Result<(), SetupError> {
        check_version()?;
        let places = places();
        assert!(places.local.is_dir());
        for folder in [&places.menu, &places.desktop, &places.windows] {
            assert!(folder.as_ref().is_some_and(|f| f.is_dir()), "{folder:?}");
        }
        Ok(())
    }

    /// The entries of a product that nobody else uses. They are removed again, whatever happens.
    #[test]
    #[ignore = "writes into the registry of the present user"]
    fn entries_of_a_trial_come_and_go() -> Result<(), Box<dyn Error>> {
        struct Clean(Product);
        impl Drop for Clean {
            fn drop(&mut self) {
                let _ = Windows.remove_entry(&self.0);
                let _ = Windows.remove_folder_menu(&self.0);
            }
        }
        let name = format!("REngine-Test-{}", std::process::id());
        let clean = Clean(Product::new(&name).ok_or("name")?);
        let product = &clean.0;
        assert_eq!(Windows.entry(product)?, None);
        assert_eq!(Windows.folder_menu(product)?, None);
        Windows.remove_entry(product)?;
        Windows.remove_folder_menu(product)?;

        let entry = Entry {
            version: Some("0.1.0".parse()?),
            folder: r"D:\Oyun Motoru ığüşöç\REngine".into(),
            size: 40 << 10,
        };
        Windows.write_entry(product, &entry)?;
        assert_eq!(Windows.entry(product)?, Some(entry.clone()));
        let key = CURRENT_USER.open(entry_key(product))?;
        let setup = format!("\"{}\"", entry.folder.join(SETUP).display());
        assert_eq!(
            key.get_string("UninstallString")?,
            format!("{setup} --uninstall --product {name}")
        );
        assert_eq!(
            key.get_string("QuietUninstallString")?,
            format!("{setup} --uninstall --product {name} --quiet")
        );
        assert_eq!(
            key.get_string("ModifyPath")?,
            format!("{setup} --product {name}")
        );

        let editor = entry.folder.join(EDITOR);
        Windows.write_folder_menu(product, &editor, "REngine ile aç")?;
        assert_eq!(Windows.folder_menu(product)?, Some(editor));
        Windows.remove_entry(product)?;
        Windows.remove_folder_menu(product)?;
        assert_eq!(Windows.entry(product)?, None);
        assert_eq!(Windows.folder_menu(product)?, None);
        assert!(open(&menu_key(product))?.is_none());
        Ok(())
    }
}
