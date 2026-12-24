//! What Setup needs from Windows: the list of installed apps, shortcuts, the menu of folders and
//! answers of the editor. The engine sees only this trait, so its tests change no real entry.

use std::{
    ffi::OsString,
    io,
    path::{Path, PathBuf},
    time::Duration,
};

use semver::Version;

/// The editor in the program folder.
pub const EDITOR: &str = "rengine_editor.exe";
/// The copy of Setup that repairs and removes the program later.
pub const SETUP: &str = "REngine-Setup.exe";

/// Name under which Windows knows the program: entry, shortcuts and folder.
///
/// A trial uses another name than the real product, so both live beside each other.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Product(String);

impl Default for Product {
    fn default() -> Self {
        Self("REngine".into())
    }
}

impl Product {
    /// A product with another name. Only letters, digits and `-` are safe in every place.
    pub fn new(name: &str) -> Option<Self> {
        let safe = |c: char| c.is_ascii_alphanumeric() || c == '-';
        let usable = name.starts_with(|c: char| c.is_ascii_alphabetic())
            && name.len() <= 40
            && name.chars().all(safe);
        usable.then(|| Self(name.into()))
    }

    /// The name.
    pub fn name(&self) -> &str {
        &self.0
    }

    /// Whether this is REngine itself and not a trial.
    pub fn real(&self) -> bool {
        *self == Self::default()
    }

    /// File name of its shortcuts.
    pub(crate) fn link(&self) -> String {
        format!("{}.lnk", self.0)
    }
}

/// The entry in the list of installed apps.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// The installed version, if the entry has a readable one.
    pub version: Option<Version>,
    /// The program folder.
    pub folder: PathBuf,
    /// Size of all files in bytes.
    pub size: u64,
}

/// How a program answered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    /// It ended with this exit code.
    Code(i32),
    /// It could not start, or it did not end in time.
    None,
}

/// The parts of Windows that Setup changes or asks.
pub trait System: Sync {
    /// The entry of a product.
    fn entry(&self, product: &Product) -> io::Result<Option<Entry>>;
    /// Create or replace the entry of a product.
    fn write_entry(&self, product: &Product, entry: &Entry) -> io::Result<()>;
    /// Remove the entry of a product. A missing one is fine.
    fn remove_entry(&self, product: &Product) -> io::Result<()>;

    /// The program that the product added to the menu of folders.
    fn folder_menu(&self, product: &Product) -> io::Result<Option<PathBuf>>;
    /// Add a program to the menu of folders.
    fn write_folder_menu(&self, product: &Product, program: &Path, text: &str) -> io::Result<()>;
    /// Remove the product from the menu of folders. A missing entry is fine.
    fn remove_folder_menu(&self, product: &Product) -> io::Result<()>;

    /// The program that a shortcut opens.
    fn shortcut(&self, link: &Path) -> Option<PathBuf>;
    /// Create or replace a shortcut.
    fn write_shortcut(&self, link: &Path, program: &Path, text: &str) -> io::Result<()>;

    /// Run a program without a window and wait for its exit code. `wait` hears how long that takes
    /// already, and ends the program with false.
    fn ask(
        &self,
        program: &Path,
        arguments: &[OsString],
        wait: &dyn Fn(Duration) -> bool,
    ) -> Answer;
    /// Move the running Setup out of the folder and delete it after its end.
    fn leave(&self, folder: &Path) -> io::Result<()>;
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::{
        collections::HashMap,
        fs,
        sync::{Mutex, MutexGuard, PoisonError},
    };

    /// What the pretended Windows holds.
    #[derive(Default)]
    pub(crate) struct State {
        pub(crate) entries: HashMap<String, Entry>,
        pub(crate) menus: HashMap<String, PathBuf>,
        /// Exit codes of the editor by argument.
        pub(crate) answers: HashMap<&'static str, i32>,
        /// Every question to the editor, with the program that was asked.
        pub(crate) asked: Vec<(PathBuf, Vec<OsString>)>,
        /// The next change of the entry fails.
        pub(crate) refuse_entry: bool,
        /// Shortcuts cannot be written.
        pub(crate) refuse_links: bool,
        /// The folder that the running Setup left.
        pub(crate) left: Option<PathBuf>,
    }

    /// Windows for tests. Shortcuts are text files with the path of the program.
    #[derive(Default)]
    pub(crate) struct Pretended(Mutex<State>);

    impl Pretended {
        pub(crate) fn state(&self) -> MutexGuard<'_, State> {
            self.0.lock().unwrap_or_else(PoisonError::into_inner)
        }
    }

    impl System for Pretended {
        fn entry(&self, product: &Product) -> io::Result<Option<Entry>> {
            Ok(self.state().entries.get(product.name()).cloned())
        }
        fn write_entry(&self, product: &Product, entry: &Entry) -> io::Result<()> {
            let mut state = self.state();
            if std::mem::take(&mut state.refuse_entry) {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            state.entries.insert(product.name().into(), entry.clone());
            Ok(())
        }
        fn remove_entry(&self, product: &Product) -> io::Result<()> {
            self.state().entries.remove(product.name());
            Ok(())
        }
        fn folder_menu(&self, product: &Product) -> io::Result<Option<PathBuf>> {
            Ok(self.state().menus.get(product.name()).cloned())
        }
        fn write_folder_menu(&self, product: &Product, program: &Path, _: &str) -> io::Result<()> {
            let mut state = self.state();
            state.menus.insert(product.name().into(), program.into());
            Ok(())
        }
        fn remove_folder_menu(&self, product: &Product) -> io::Result<()> {
            self.state().menus.remove(product.name());
            Ok(())
        }
        fn shortcut(&self, link: &Path) -> Option<PathBuf> {
            fs::read_to_string(link).ok().map(PathBuf::from)
        }
        fn write_shortcut(&self, link: &Path, program: &Path, _: &str) -> io::Result<()> {
            if self.state().refuse_links {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            fs::write(link, program.to_string_lossy().as_bytes())
        }
        fn ask(
            &self,
            program: &Path,
            arguments: &[OsString],
            wait: &dyn Fn(Duration) -> bool,
        ) -> Answer {
            if !wait(Duration::ZERO) {
                return Answer::None;
            }
            let mut state = self.state();
            state.asked.push((program.into(), arguments.to_vec()));
            if !program.is_file() {
                return Answer::None;
            }
            let first = arguments.first().and_then(|a| a.to_str());
            let code = first.and_then(|a| state.answers.get(a)).copied();
            Answer::Code(code.unwrap_or(0))
        }
        fn leave(&self, folder: &Path) -> io::Result<()> {
            fs::remove_file(folder.join(SETUP))?;
            self.state().left = Some(folder.into());
            Ok(())
        }
    }

    #[test]
    fn a_product_name_is_safe_in_every_place() {
        assert!(Product::default().real());
        assert_eq!(Product::new("REngine"), Some(Product::default()));
        let trial = Product::new("REngine-Deneme");
        assert!(trial.is_some_and(|p| !p.real() && p.link() == "REngine-Deneme.lnk"));
        let long = "a".repeat(41);
        for name in [
            "",
            "-a",
            "1a",
            "a b",
            r"a\b",
            "a/b",
            "a.b",
            "Oyunş",
            "a\0",
            long.as_str(),
        ] {
            assert_eq!(Product::new(name), None, "{name:?}");
        }
    }
}
