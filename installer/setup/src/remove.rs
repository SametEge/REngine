//! Remove the program. Projects and settings stay unless the user chose otherwise, one by one.

use std::{
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

use crate::{
    error::{Note, SetupError},
    files::{self, below, direct, in_use, within},
    install::{empty_folders, guard, ours_in_menu, sweep, unlink},
    package::Manifest,
    places::{Places, RECORD, Record, is_project},
    progress::{Progress, Step},
    system::{Answer, EDITOR, Product, SETUP, System},
};

/// The editor deletes its keys and settings in a moment.
const PATIENCE: Duration = Duration::from_secs(60);
/// Answer of the editor: a window of this user is open.
const OPEN: Answer = Answer::Code(20);

/// Everything that one removal needs to know.
pub struct Removal<'a> {
    /// Windows.
    pub system: &'a dyn System,
    /// Folders of the user.
    pub places: &'a Places,
    /// The running Setup.
    pub setup: &'a Path,
    /// Name of the product.
    pub product: &'a Product,
    /// The program folder.
    pub folder: &'a Path,
    /// Files of the package in this Setup, for a folder without its list.
    pub manifest: Option<&'a Manifest>,
    /// Also delete settings, chats and saved accounts.
    pub settings: bool,
    /// Also delete these projects, which the user has seen by name.
    pub projects: &'a [PathBuf],
}

/// Remove the program, and the personal data that was chosen.
pub fn remove(job: &Removal<'_>, progress: &Progress) -> Result<Vec<Note>, SetupError> {
    progress.at(Step::Preparing, 0.);
    let folder = job.folder;
    guard(job.places, folder)?;
    if (job.settings || !job.projects.is_empty()) && !job.places.may_delete_data(job.product) {
        return Err(SetupError::Argument("personal data in a trial".into()));
    }
    let record = Record::read(folder).filter(|r| r.product == job.product.name());
    let names: Vec<String> = match (&record, job.manifest) {
        (Some(record), _) => record.files.iter().map(|f| f.path.clone()).collect(),
        (None, Some(manifest)) => manifest.files.iter().map(|f| f.path.clone()).collect(),
        (None, None) => vec![],
    };
    let entry = job.system.entry(job.product).map_err(SetupError::Entry)?;
    let entry = entry.filter(|e| within(&e.folder, folder) || !e.folder.exists());
    if record.is_none() && entry.is_none() {
        return Err(SetupError::Missing);
    }
    let files = names
        .iter()
        .filter(|name| *name != SETUP)
        .filter_map(|name| Some((name, below(folder, name)?)))
        .filter(|(_, place)| place.is_file() && direct(folder, place));
    let files: Vec<_> = files.collect();
    let busy: Vec<_> = files
        .iter()
        .filter(|(_, place)| in_use(place))
        .map(|(name, _)| (*name).clone())
        .collect();
    if !busy.is_empty() {
        return Err(SetupError::InUse(busy));
    }
    let mut notes = personal(job, progress)?;
    progress.commit()?;
    let count = files.len().max(1) as f32;
    for (n, (_, place)) in files.iter().enumerate() {
        progress.at(Step::Files, n as f32 / count);
        // After a failure the entry and Setup are still there for another try.
        files::delete(place)?;
    }
    progress.at(Step::Registering, 0.);
    for place in [&job.places.menu, &job.places.desktop]
        .into_iter()
        .flatten()
    {
        unlink(job.system, &place.join(job.product.link()), folder);
    }
    if ours_in_menu(job.system, job.product, folder) {
        let _ = job.system.remove_folder_menu(job.product);
    }
    if entry.is_some() {
        job.system
            .remove_entry(job.product)
            .map_err(SetupError::Entry)?;
    }
    progress.at(Step::Cleaning, 0.);
    sweep(folder);
    let mut complete = files::delete(&folder.join(RECORD)).is_ok();
    let kept = folder.join(SETUP);
    if kept.exists() {
        complete &= if within(job.setup, folder) {
            job.system.leave(folder).is_ok()
        } else {
            files::delete(&kept).is_ok()
        };
    }
    empty_folders(folder, names.iter().map(String::as_str));
    if (files::patiently(|| fs::remove_dir(folder)).is_err() && folder.exists()) || !complete {
        notes.push(Note::FilesLeft(folder.into()));
    }
    progress.at(Step::Cleaning, 1.);
    Ok(notes)
}

/// Delete the chosen personal data. The editor deletes its own keys and settings, because only it
/// knows them all. Nothing is deleted while it is open.
fn personal(job: &Removal<'_>, progress: &Progress) -> Result<Vec<Note>, SetupError> {
    let mut notes = vec![];
    if !job.settings && job.projects.is_empty() {
        return Ok(notes);
    }
    let editor = job.folder.join(EDITOR);
    let ask = |argument: &str, value: Option<OsString>| {
        let arguments: Vec<_> = [argument.into()].into_iter().chain(value).collect();
        job.system.ask(&editor, &arguments, &|time| time < PATIENCE)
    };
    if ask("--running", None) == OPEN {
        return Err(SetupError::InUse(vec![EDITOR.into()]));
    }
    progress.commit()?;
    let count = job.projects.len().max(1) as f32;
    let mut left = vec![];
    for (n, project) in job.projects.iter().enumerate() {
        progress.at(Step::Deleting, n as f32 / count);
        let listed = project.parent() == Some(&job.places.projects()) && is_project(project);
        if !listed || fs::remove_dir_all(project).is_err() {
            left.push(project.clone());
        }
    }
    if !left.is_empty() {
        notes.push(Note::ProjectsLeft(left));
    }
    if job.settings {
        progress.at(Step::Deleting, 1.);
        let keys = ask("--forget-accounts", Some(job.product.name().into()));
        if keys != Answer::Code(0) {
            notes.push(Note::KeysLeft);
        }
        let data = job.places.data();
        if data.exists() && ask("--forget-settings", Some(data.clone().into())) != Answer::Code(0) {
            notes.push(Note::SettingsLeft(data));
        }
    }
    // Only empty folders disappear here.
    for folder in [job.places.projects(), job.places.data()] {
        let _ = fs::remove_dir(folder);
    }
    Ok(notes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::install::{
        install,
        tests::{Desk, version_1},
    };
    use std::error::Error;

    impl Desk {
        fn removal<'a>(&'a self, setup: &'a Path) -> Removal<'a> {
            Removal {
                system: &*self.system,
                places: &self.places,
                setup,
                product: &self.product,
                folder: &self.folder,
                manifest: None,
                settings: false,
                projects: &[],
            }
        }

        /// An installed program and a user with settings and two projects.
        fn used() -> Result<Self, Box<dyn Error>> {
            let desk = Self::new()?;
            desk.install(&version_1()?)?;
            let data = desk.places.data();
            fs::create_dir_all(data.join("settings"))?;
            fs::write(data.join("settings").join("user.json"), "{}")?;
            for name in ["Araba", "Kristal Avı"] {
                let project = desk.places.projects().join(name);
                fs::create_dir_all(project.join("assets"))?;
                fs::write(project.join("scene.json"), "{}")?;
            }
            Ok(desk)
        }

        fn nothing_installed(&self) -> Result<(), Box<dyn Error>> {
            assert!(!self.folder.exists());
            assert_eq!(self.system.entry(&self.product)?, None);
            assert_eq!(self.system.folder_menu(&self.product)?, None);
            assert_eq!(self.link(&self.places.menu), None);
            assert_eq!(self.link(&self.places.desktop), None);
            Ok(())
        }
    }

    #[test]
    fn the_program_goes_and_everything_personal_stays() -> Result<(), Box<dyn Error>> {
        let desk = Desk::used()?;
        let package = version_1()?;
        let mut job = desk.job(&package);
        job.folder_menu = true;
        install(&job, &Progress::default())?;
        desk.system.state().asked.clear();
        let kept = desk.folder.join(SETUP);
        assert_eq!(remove(&desk.removal(&kept), &Progress::default())?, []);
        desk.nothing_installed()?;
        assert_eq!(desk.system.state().left, Some(desk.folder.clone()));
        assert_eq!(desk.places.listed_projects().len(), 2);
        assert!(desk.places.data().join("settings/user.json").exists());
        assert_eq!(desk.system.state().asked, [], "nobody touches the data");
        // A second removal has nothing to do.
        let again = remove(&desk.removal(&desk.setup), &Progress::default());
        assert!(matches!(again, Err(SetupError::Missing)));
        Ok(())
    }

    #[test]
    fn a_downloaded_setup_removes_the_kept_copy_itself() -> Result<(), Box<dyn Error>> {
        let desk = Desk::used()?;
        assert_eq!(
            remove(&desk.removal(&desk.setup), &Progress::default())?,
            []
        );
        desk.nothing_installed()?;
        assert_eq!(desk.system.state().left, None);
        assert!(desk.setup.exists());
        Ok(())
    }

    #[test]
    fn files_of_the_user_stay_in_the_folder() -> Result<(), Box<dyn Error>> {
        let desk = Desk::used()?;
        fs::write(desk.folder.join("notlarım.txt"), "mine")?;
        fs::write(desk.folder.join("licenses").join("mine.txt"), "mine")?;
        let notes = remove(&desk.removal(&desk.setup), &Progress::default())?;
        assert_eq!(notes, [Note::FilesLeft(desk.folder.clone())]);
        let left: Vec<_> = desk.files()?.into_iter().map(|(name, _)| name).collect();
        assert_eq!(left, ["licenses/", "licenses/mine.txt", "notlarım.txt"]);
        assert_eq!(desk.system.entry(&desk.product)?, None);
        Ok(())
    }

    #[test]
    fn personal_data_goes_only_by_choice_and_through_the_editor() -> Result<(), Box<dyn Error>> {
        let desk = Desk::used()?;
        let projects = desk.places.listed_projects();
        let elsewhere = desk.places.local.join("Başka Proje");
        fs::create_dir_all(&elsewhere)?;
        fs::write(elsewhere.join("scene.json"), "{}")?;
        let chosen = [projects[0].clone(), elsewhere.clone()];
        let mut job = desk.removal(&desk.setup);
        job.settings = true;
        job.projects = &chosen;
        desk.system.state().asked.clear();
        let notes = remove(&job, &Progress::default())?;
        assert_eq!(notes, [Note::ProjectsLeft(vec![elsewhere.clone()])]);
        assert!(elsewhere.exists(), "not in the usual folder");
        assert_eq!(desk.places.listed_projects(), projects[1..]);
        let asked = desk.system.state().asked.clone();
        let editor = desk.folder.join(EDITOR);
        assert!(asked.iter().all(|(program, _)| *program == editor));
        let data = desk.places.data().into_os_string();
        let asked: Vec<_> = asked.into_iter().map(|(_, a)| a).collect();
        assert_eq!(
            asked,
            [
                vec![OsString::from("--running")],
                vec!["--forget-accounts".into(), "REngine".into()],
                vec!["--forget-settings".into(), data],
            ]
        );
        desk.nothing_installed()
    }

    #[test]
    fn an_open_editor_saves_the_personal_data_and_the_program() -> Result<(), Box<dyn Error>> {
        let desk = Desk::used()?;
        desk.system.state().answers.insert("--running", 20);
        let projects = desk.places.listed_projects();
        for (settings, projects) in [(true, &[][..]), (false, &projects[..])] {
            let mut job = desk.removal(&desk.setup);
            job.settings = settings;
            job.projects = projects;
            let result = remove(&job, &Progress::default());
            assert!(matches!(result, Err(SetupError::InUse(names)) if names == [EDITOR]));
        }
        assert_eq!(desk.places.listed_projects().len(), 2);
        assert!(desk.folder.join(EDITOR).exists());
        assert!(desk.system.entry(&desk.product)?.is_some());
        Ok(())
    }

    #[test]
    fn what_the_editor_could_not_delete_is_named() -> Result<(), Box<dyn Error>> {
        let desk = Desk::used()?;
        desk.system.state().answers.insert("--forget-accounts", 1);
        desk.system.state().answers.insert("--forget-settings", 1);
        let mut job = desk.removal(&desk.setup);
        job.settings = true;
        let notes = remove(&job, &Progress::default())?;
        let data = desk.places.data();
        assert_eq!(notes, [Note::KeysLeft, Note::SettingsLeft(data)]);
        desk.nothing_installed()
    }

    #[test]
    fn a_trial_cannot_reach_real_data() -> Result<(), Box<dyn Error>> {
        let mut desk = Desk::used()?;
        desk.places.redirected = false;
        desk.product = Product::new("REngine-Deneme").unwrap_or_default();
        desk.folder = desk.places.suggestion(&desk.product);
        desk.install(&version_1()?)?;
        let projects = desk.places.listed_projects();
        for (settings, projects) in [(true, &[][..]), (false, &projects[..])] {
            let mut job = desk.removal(&desk.setup);
            job.settings = settings;
            job.projects = projects;
            let result = remove(&job, &Progress::default());
            assert!(matches!(result, Err(SetupError::Argument(_))));
        }
        assert_eq!(desk.places.listed_projects().len(), 2);
        // The trial itself goes, and the real program beside it stays.
        remove(&desk.removal(&desk.setup), &Progress::default())?;
        desk.nothing_installed()?;
        let real = desk.places.suggestion(&Product::default());
        assert!(real.join(EDITOR).exists());
        assert!(desk.system.entry(&Product::default())?.is_some());
        Ok(())
    }

    #[test]
    fn a_folder_without_its_list_is_cleaned_by_the_package() -> Result<(), Box<dyn Error>> {
        let desk = Desk::used()?;
        fs::write(desk.folder.join(RECORD), "damaged")?;
        let package = version_1()?;
        let mut job = desk.removal(&desk.setup);
        job.manifest = Some(package.manifest());
        assert_eq!(remove(&job, &Progress::default())?, []);
        desk.nothing_installed()?;

        // Nothing but the entry is left after the user deleted the folder.
        desk.install(&version_1()?)?;
        fs::remove_dir_all(&desk.folder)?;
        assert_eq!(
            remove(&desk.removal(&desk.setup), &Progress::default())?,
            []
        );
        desk.nothing_installed()
    }

    #[test]
    fn a_changed_list_deletes_nothing_outside() -> Result<(), Box<dyn Error>> {
        let desk = Desk::used()?;
        let outside = desk.places.local.join("Programs").join("important.txt");
        fs::write(&outside, "mine")?;
        let file = desk.folder.join(RECORD);
        let text = fs::read_to_string(&file)?;
        let changed = text.replace("rengine_player.exe", "../important.txt");
        assert_ne!(changed, text);
        fs::write(&file, changed)?;
        let notes = remove(&desk.removal(&desk.setup), &Progress::default())?;
        assert_eq!(notes, [Note::FilesLeft(desk.folder.clone())]);
        assert_eq!(fs::read_to_string(&outside)?, "mine");
        assert!(desk.folder.join("rengine_player.exe").exists());
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn a_link_inside_the_folder_is_not_followed() -> Result<(), Box<dyn Error>> {
        let desk = Desk::used()?;
        let outside = desk.places.local.join("Belgeler");
        fs::create_dir_all(&outside)?;
        fs::write(outside.join("a.txt"), "mine")?;
        fs::remove_dir_all(desk.folder.join("licenses"))?;
        let link = desk.folder.join("licenses");
        let done = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .args([&link, &outside])
            .output()?;
        assert!(done.status.success());
        let notes = remove(&desk.removal(&desk.setup), &Progress::default())?;
        assert_eq!(fs::read_to_string(outside.join("a.txt"))?, "mine");
        // The link itself was not written by Setup, so it is only named.
        assert_eq!(notes, [Note::FilesLeft(desk.folder.clone())]);
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn an_open_player_stops_the_removal() -> Result<(), Box<dyn Error>> {
        use std::os::windows::fs::OpenOptionsExt;
        let desk = Desk::used()?;
        let before = desk.files()?;
        let player = fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(desk.folder.join("rengine_player.exe"))?;
        let result = remove(&desk.removal(&desk.setup), &Progress::default());
        assert!(matches!(result, Err(SetupError::InUse(n)) if n == ["rengine_player.exe"]));
        assert_eq!(desk.files()?, before);
        drop(player);
        assert_eq!(
            remove(&desk.removal(&desk.setup), &Progress::default())?,
            []
        );
        desk.nothing_installed()
    }
}
