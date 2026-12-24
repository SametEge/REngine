//! Folders of the user, and what is already installed there.

use std::{
    fs, io,
    path::{Component, Path, PathBuf, Prefix},
};

use semver::Version;
use serde::{Deserialize, Serialize};

use crate::{
    error::{FolderProblem, SetupError},
    files::{FileEntry, overlaps, usual, within},
    install::unfinished,
    system::{EDITOR, Product, System},
};

/// The list of installed files beside the program.
pub(crate) const RECORD: &str = "setup.json";
/// Layout of the list. A list with another number is not touched.
const FORMAT: u32 = 1;

/// Folders of the present Windows user.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Places {
    /// `%LOCALAPPDATA%`, read like the editor reads it.
    pub local: PathBuf,
    /// Programs in the Start menu.
    pub menu: Option<PathBuf>,
    /// The desktop.
    pub desktop: Option<PathBuf>,
    /// The folder of Windows itself.
    pub windows: Option<PathBuf>,
    /// `%LOCALAPPDATA%` leads to another place than usual, as in a trial.
    pub redirected: bool,
}

impl Places {
    /// Settings, chats, accounts and new projects of the user. Programs never go there.
    pub fn data(&self) -> PathBuf {
        self.local.join("REngine")
    }

    /// The usual folder for new projects.
    pub fn projects(&self) -> PathBuf {
        self.data().join("Projeler")
    }

    /// The suggested program folder. No other user and no administrator is involved there.
    pub fn suggestion(&self, product: &Product) -> PathBuf {
        self.local.join("Programs").join(product.name())
    }

    /// Whether Setup may offer to delete personal data. A trial must never reach the real one.
    pub fn may_delete_data(&self, product: &Product) -> bool {
        product.real() || self.redirected
    }

    /// A file beside Setup that Windows could load instead of its own library. Some libraries are
    /// looked for beside the program first, and a web page can put a file into the folder of
    /// downloads.
    pub fn foreign_library(&self, setup: &Path) -> Option<PathBuf> {
        let system = self.windows.as_ref()?.join("System32");
        let files = fs::read_dir(setup.parent()?).ok()?;
        files.flatten().map(|file| file.path()).find(|file| {
            let library = file
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("dll"));
            library && file.file_name().is_some_and(|n| system.join(n).is_file())
        })
    }

    /// Projects in the usual folder, by name. Projects in other places are not Setup's business.
    pub fn listed_projects(&self) -> Vec<PathBuf> {
        let Ok(folders) = fs::read_dir(self.projects()) else {
            return vec![];
        };
        let mut folders: Vec<_> = folders
            .filter_map(|entry| entry.ok().map(|e| e.path()))
            .filter(|path| is_project(path))
            .collect();
        folders.sort();
        folders
    }

    /// The program folder for a choice of the user.
    ///
    /// A folder with other files gets a folder of its own inside, because everything in the
    /// program folder belongs to one program.
    pub fn program_folder(&self, product: &Product, chosen: &Path) -> Result<PathBuf, SetupError> {
        let problem = |problem| SetupError::Folder(problem, chosen.into());
        if !local(chosen) {
            return Err(problem(FolderProblem::Place));
        }
        // A run that broke off has not written its list yet.
        let ours = |p: &Path| {
            Record::read(p).is_some_and(|r| r.product == product.name())
                || !unfinished(p).is_empty()
        };
        let free = |p: &Path| match fs::read_dir(p) {
            Ok(mut files) => files.next().is_none(),
            Err(e) => e.kind() == io::ErrorKind::NotFound,
        };
        let mut folder: PathBuf = usual(chosen).components().collect();
        if folder.file_name().is_none() || (!ours(&folder) && !free(&folder)) {
            folder.push(product.name());
        }
        if self.windows.as_ref().is_some_and(|w| within(&folder, w)) {
            return Err(problem(FolderProblem::Windows));
        }
        if overlaps(&folder, &self.data()) {
            return Err(problem(FolderProblem::Data));
        }
        if !ours(&folder) && !free(&folder) {
            return Err(problem(FolderProblem::Occupied));
        }
        Ok(folder)
    }
}

/// Whether a path is complete and lies on a drive. A program on a network folder starts slowly
/// and disappears with the network.
fn local(path: &Path) -> bool {
    let mut parts = path.components();
    let drive = match parts.next() {
        Some(Component::Prefix(p)) => matches!(p.kind(), Prefix::Disk(_)),
        Some(Component::RootDir) => cfg!(not(windows)),
        _ => false,
    };
    drive && path.is_absolute() && !parts.any(|p| p == Component::ParentDir)
}

/// A project is a real folder with a scene. A link to another place does not count.
pub(crate) fn is_project(path: &Path) -> bool {
    path.symlink_metadata().is_ok_and(|m| m.is_dir()) && path.join("scene.json").is_file()
}

/// What Setup wrote into a folder. Removal deletes exactly this.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    format: u32,
    /// Name of the product.
    pub product: String,
    /// Installed version.
    pub version: Version,
    /// Installed files without this list.
    pub files: Vec<FileEntry>,
}

impl Record {
    pub(crate) fn new(product: &Product, version: Version, files: Vec<FileEntry>) -> Self {
        Self {
            format: FORMAT,
            product: product.name().into(),
            version,
            files,
        }
    }

    /// The list in a folder. A missing, damaged or newer one counts as none.
    pub fn read(folder: &Path) -> Option<Self> {
        let text = fs::read(folder.join(RECORD)).ok()?;
        serde_json::from_slice(&text)
            .ok()
            .filter(|r: &Self| r.format == FORMAT)
    }

    pub(crate) fn write(&self, folder: &Path) -> Result<(), SetupError> {
        let place = folder.join(RECORD);
        let text = serde_json::to_vec_pretty(self)
            .map_err(|e| SetupError::File(place.clone(), e.into()))?;
        let write = || {
            use io::Write;
            let mut file = fs::File::create_new(&place)?;
            file.write_all(&text)?;
            file.sync_all()
        };
        write().map_err(|e| SetupError::file(&place, e))
    }

    /// Size of all files in bytes.
    pub fn size(&self) -> u64 {
        self.files.iter().map(|f| f.size).sum()
    }
}

/// An installed program.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Installed {
    /// The program folder.
    pub folder: PathBuf,
    /// Its version, unless both the list and the entry are damaged.
    pub version: Option<Version>,
    /// A shortcut on the desktop opens it.
    pub desktop: bool,
    /// The menu of folders opens it.
    pub folder_menu: bool,
}

/// Look for the program: beside the running Setup, then in the list of apps, then in the
/// suggested folder.
pub fn find(
    system: &dyn System,
    places: &Places,
    product: &Product,
    setup: &Path,
) -> Option<Installed> {
    let record = |folder: &Path| Record::read(folder).filter(|r| r.product == product.name());
    let entry = system.entry(product).ok().flatten();
    let (folder, version) = setup
        .parent()
        .and_then(|folder| Some((folder.into(), Some(record(folder)?.version))))
        .or_else(|| {
            let entry = entry.filter(|e| e.folder.is_absolute())?;
            let version = record(&entry.folder).map(|r| r.version).or(entry.version);
            Some((entry.folder, version))
        })
        .or_else(|| {
            let folder = places.suggestion(product);
            let version = record(&folder)?.version;
            Some((folder, Some(version)))
        })?;
    let program = folder.join(EDITOR);
    let opens = |target: Option<PathBuf>| target.is_some_and(|t| within(&t, &folder));
    let desktop = places.desktop.as_ref().map(|d| d.join(product.link()));
    Some(Installed {
        desktop: opens(desktop.and_then(|link| system.shortcut(&link))),
        folder_menu: opens(system.folder_menu(product).ok().flatten()),
        version: version.filter(|_| program.exists() || folder.join(RECORD).exists()),
        folder,
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::system::{Entry, tests::Pretended};
    use std::error::Error;

    /// Folders of a pretended user below a temporary one.
    pub(crate) fn places(root: &Path) -> io::Result<Places> {
        // The real path, because Windows may hand out a short one for temporary files.
        let root = root.canonicalize()?;
        let text = root.to_string_lossy();
        let root = PathBuf::from(text.strip_prefix(r"\\?\").unwrap_or(&text));
        let places = Places {
            local: root.join("Local"),
            menu: Some(root.join("Start Menu")),
            desktop: Some(root.join("Masaüstü")),
            windows: Some(root.join("Windows")),
            redirected: true,
        };
        for folder in [
            &places.local,
            &root.join("Start Menu"),
            &root.join("Masaüstü"),
        ] {
            fs::create_dir_all(folder)?;
        }
        Ok(places)
    }

    #[test]
    fn a_folder_with_other_files_gets_one_of_its_own() -> Result<(), Box<dyn Error>> {
        let root = tempfile::tempdir()?;
        let places = places(root.path())?;
        let product = Product::default();
        let base = places.local.join("Oyunlar");
        fs::create_dir(&base)?;
        // Empty and missing folders are used as they are.
        assert_eq!(places.program_folder(&product, &base)?, base);
        let missing = base.join("Yeni").join("Klasör");
        assert_eq!(places.program_folder(&product, &missing)?, missing);
        fs::write(base.join("tatil.jpg"), "x")?;
        assert_eq!(
            places.program_folder(&product, &base)?,
            base.join("REngine")
        );
        // A drive has no name of its own.
        let drive = base.ancestors().last().unwrap_or(&base);
        assert_eq!(
            places.program_folder(&product, drive)?,
            drive.join("REngine")
        );
        // The inner folder is taken as well.
        fs::create_dir(base.join("REngine"))?;
        fs::write(base.join("REngine").join("notlar.txt"), "x")?;
        assert!(matches!(
            places.program_folder(&product, &base),
            Err(SetupError::Folder(FolderProblem::Occupied, _))
        ));
        // A run that broke off continues in its own folder.
        let inner = base.join("REngine");
        fs::create_dir(inner.join(".setup-a1"))?;
        assert_eq!(places.program_folder(&product, &base)?, inner);
        fs::remove_dir(inner.join(".setup-a1"))?;
        // An installed program is found again.
        let version = Version::new(1, 0, 0);
        Record::new(&product, version, vec![]).write(&inner)?;
        assert_eq!(places.program_folder(&product, &base)?, inner);
        assert_eq!(places.program_folder(&product, &inner)?, inner);
        let other = Product::new("REngine-Deneme").unwrap_or_default();
        assert_eq!(
            places.program_folder(&other, &inner)?,
            inner.join("REngine-Deneme")
        );
        Ok(())
    }

    #[test]
    fn a_false_system_library_beside_setup_is_found() -> Result<(), Box<dyn Error>> {
        let root = tempfile::tempdir()?;
        let places = places(root.path())?;
        let system = root.path().join("Windows").join("System32");
        let downloads = root.path().join("İndirilenler");
        fs::create_dir_all(&system)?;
        fs::create_dir(&downloads)?;
        fs::write(system.join("edputil.dll"), "Windows")?;
        let setup = downloads.join("REngine-0.1.0-Setup.exe");
        // Other libraries and other files of the same name are nobody's business.
        for name in ["oyun.dll", "edputil.txt", "REngine-0.1.0-Setup.exe"] {
            fs::write(downloads.join(name), "x")?;
        }
        assert_eq!(places.foreign_library(&setup), None);
        let library = downloads.join("edputil.dll");
        fs::write(&library, "x")?;
        assert_eq!(places.foreign_library(&setup), Some(library));
        assert_eq!(places.foreign_library(Path::new("")), None);
        Ok(())
    }

    #[test]
    fn personal_data_and_windows_are_no_program_folder() -> Result<(), Box<dyn Error>> {
        let root = tempfile::tempdir()?;
        let places = places(root.path())?;
        let product = Product::default();
        fs::write(places.local.join("other.txt"), "x")?;
        for chosen in [
            places.data(),
            places.data().join("Projeler"),
            // This folder is not empty, so the program would land exactly in the data.
            places.local.clone(),
        ] {
            let result = places.program_folder(&product, &chosen);
            assert!(
                matches!(result, Err(SetupError::Folder(FolderProblem::Data, _))),
                "{chosen:?} {result:?}"
            );
        }
        let windows = places.windows.clone().unwrap_or_default();
        for chosen in [windows.clone(), windows.join("Temp")] {
            assert!(matches!(
                places.program_folder(&product, &chosen),
                Err(SetupError::Folder(FolderProblem::Windows, _))
            ));
        }
        for chosen in [
            "REngine",
            "",
            r"..\REngine",
            r"\\server\share\REngine",
            "C:REngine",
        ] {
            assert!(
                matches!(
                    places.program_folder(&product, Path::new(chosen)),
                    Err(SetupError::Folder(FolderProblem::Place, _))
                ),
                "{chosen}"
            );
        }
        let up = places.local.join("a").join("..").join("REngine");
        assert!(places.program_folder(&product, &up).is_err());
        Ok(())
    }

    #[test]
    fn only_folders_with_a_scene_are_projects() -> Result<(), Box<dyn Error>> {
        let root = tempfile::tempdir()?;
        let places = places(root.path())?;
        assert_eq!(places.listed_projects(), [] as [PathBuf; 0]);
        let folder = places.projects();
        for name in ["Kristal Avı", "Araba", "Notlarım"] {
            fs::create_dir_all(folder.join(name))?;
        }
        for name in ["Kristal Avı", "Araba"] {
            fs::write(folder.join(name).join("scene.json"), "{}")?;
        }
        fs::write(folder.join("scene.json"), "{}")?;
        assert_eq!(
            places.listed_projects(),
            [folder.join("Araba"), folder.join("Kristal Avı")]
        );
        Ok(())
    }

    #[test]
    fn a_trial_reaches_personal_data_only_in_another_place() {
        let mut places = Places::default();
        let trial = Product::new("REngine-Deneme").unwrap_or_default();
        assert!(places.may_delete_data(&Product::default()));
        assert!(!places.may_delete_data(&trial));
        places.redirected = true;
        assert!(places.may_delete_data(&trial));
    }

    #[test]
    fn the_program_is_found_in_three_places() -> Result<(), Box<dyn Error>> {
        let root = tempfile::tempdir()?;
        let places = places(root.path())?;
        let system = Pretended::default();
        let product = Product::default();
        let download = places.local.join("İndirilenler").join("REngine-Setup.exe");
        let look = |setup: &Path| find(&system, &places, &product, setup);
        assert_eq!(look(&download), None);

        // Only the files are there, for example after the profile came from a backup.
        let usual = places.suggestion(&product);
        fs::create_dir_all(&usual)?;
        Record::new(&product, Version::new(1, 0, 0), vec![]).write(&usual)?;
        let found = look(&download).map(|i| (i.folder, i.version));
        assert_eq!(found, Some((usual.clone(), Some(Version::new(1, 0, 0)))));

        // The list of apps wins, and the list beside the program knows the version best.
        let chosen = places.local.join("Oyun Motoru");
        fs::create_dir_all(&chosen)?;
        let entry = Entry {
            version: Some(Version::new(1, 1, 0)),
            folder: chosen.clone(),
            size: 1,
        };
        system.write_entry(&product, &entry)?;
        let found = look(&download).map(|i| (i.folder, i.version));
        assert_eq!(found, Some((chosen.clone(), None)), "the files are gone");
        fs::write(chosen.join(EDITOR), "x")?;
        let found = look(&download).map(|i| i.version);
        assert_eq!(found, Some(Some(Version::new(1, 1, 0))), "from the entry");
        Record::new(&product, Version::new(1, 2, 0), vec![]).write(&chosen)?;
        let found = look(&download).map(|i| i.version);
        assert_eq!(found, Some(Some(Version::new(1, 2, 0))));

        // The kept copy belongs to its own folder.
        let found = look(&usual.join("REngine-Setup.exe")).map(|i| i.folder);
        assert_eq!(found, Some(usual));
        Ok(())
    }

    #[test]
    fn a_damaged_list_counts_as_none() -> Result<(), Box<dyn Error>> {
        let root = tempfile::tempdir()?;
        let record = Record::new(&Product::default(), Version::new(1, 0, 0), vec![]);
        record.write(root.path())?;
        assert_eq!(Record::read(root.path()), Some(record));
        let file = root.path().join(RECORD);
        let text = fs::read_to_string(&file)?;
        fs::write(&file, text.replace("\"format\": 1", "\"format\": 2"))?;
        assert_eq!(Record::read(root.path()), None);
        fs::write(&file, &text[..text.len() / 2])?;
        assert_eq!(Record::read(root.path()), None);
        Ok(())
    }
}
