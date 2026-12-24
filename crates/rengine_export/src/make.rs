//! Writes the finished game next to its final place, tests it and only then moves it there.

use std::{
    fs, io,
    path::{Path, PathBuf},
    thread::sleep,
    time::Duration,
};

use rengine_game::{
    package::{ASSETS, DATA, MANIFEST, SelfTest},
    project,
    trial::Outcome,
};
use tempfile::{NamedTempFile, TempDir};
use thiserror::Error;

use crate::{
    Cancelled, Progress, Report, Settings, Step, Target, archive,
    check::{self, Content},
    names, notes, program, steam,
};

/// Paths below the game folder, with `/` between the parts, and their content.
pub(crate) type Files = Vec<(String, Vec<u8>)>;

/// Notices of the open source software inside the player program.
const LICENSES: &str = include_str!("../../rengine_player/licenses.txt");

/// Why there is no finished game.
#[derive(Debug, Error)]
pub enum ExportError {
    /// The author stopped the export.
    #[error("Export canceled. Nothing was left behind.")]
    Cancelled,
    /// The checks found something that must be fixed first.
    #[error("The game cannot be exported yet. Fix the problems in the list first.")]
    Blocked(Report),
    /// The chosen folder is not usable.
    #[error("Choose an existing folder for the finished game.")]
    Folder,
    /// The drive refused the files.
    #[error(
        "Could not write to the chosen folder. Check its free space and permissions, or choose another folder."
    )]
    Write(#[source] io::Error),
    /// The copied program gave no answer.
    #[error(
        "The finished game did not start on this computer, so nothing was exported. An antivirus program may have stopped it."
    )]
    Silent,
    /// The copied program found a problem in its files.
    #[error("The finished game failed its own test, so nothing was exported: {0}")]
    Test(String),
    /// The files on the drive differ from what was written.
    #[error("The finished files could not be read back correctly. Check the drive and try again.")]
    Verify,
}

impl From<Cancelled> for ExportError {
    fn from(_: Cancelled) -> Self {
        Self::Cancelled
    }
}

impl From<io::Error> for ExportError {
    fn from(error: io::Error) -> Self {
        Self::Write(error)
    }
}

impl From<zip::result::ZipError> for ExportError {
    fn from(error: zip::result::ZipError) -> Self {
        Self::Write(error.into())
    }
}

/// A finished export.
#[derive(Debug)]
pub struct Finished {
    /// The ZIP file, or the folder for a store.
    pub path: PathBuf,
    /// Size of the ZIP file, or of all files in the folder.
    pub bytes: u64,
    /// What the finished game found out about itself.
    pub test: SelfTest,
    /// Results of the checks before the export.
    pub report: Report,
}

/// Check a saved project and write the game for the chosen target. Existing files are never
/// replaced, and a failed or stopped export leaves nothing behind.
pub fn export(
    project: &Path,
    program: &Path,
    settings: &Settings,
    progress: &Progress,
) -> Result<Finished, ExportError> {
    if !settings.folder.is_absolute() || !settings.folder.is_dir() {
        return Err(ExportError::Folder);
    }
    let (report, content) = check::examine(project, program, settings, progress)?;
    let Some(content) = content else {
        return Err(ExportError::Blocked(report));
    };
    let work = tempfile::Builder::new()
        .prefix(".rengine-export-")
        .tempdir_in(&settings.folder)?;
    let result = build(work.path(), content, settings, progress);
    remove(work);
    let (path, bytes, test) = result?;
    Ok(Finished {
        path,
        bytes,
        test,
        report,
    })
}

/// Names of the result, its program and the folder with the player's files.
struct Names {
    /// Folder in the archive, or the folder for a store.
    root: String,
    program: String,
    /// Part of the root that players receive.
    game: &'static str,
}

impl Names {
    fn new(title: &str, target: Target) -> Self {
        // Build tools of the stores are safest with plain letters.
        let plain = names::plain(title);
        let (root, name, game) = match target {
            Target::Friend => (names::file(title), names::file(title), ""),
            Target::Steam => (format!("{plain}-Steam"), plain, "content"),
            Target::Epic => (format!("{plain}-Epic"), plain, "build"),
        };
        Self {
            root,
            program: format!("{name}.exe"),
            game,
        }
    }
}

fn build(
    work: &Path,
    content: Content,
    settings: &Settings,
    progress: &Progress,
) -> Result<(PathBuf, u64, SelfTest), ExportError> {
    progress.enter(Step::Copy)?;
    let names = Names::new(&content.title, settings.target);
    let last = free(&settings.folder, &names.root, settings.target);
    let extra = beside(&content.title, &names, &last, settings);
    let expected = Expected::of(&content);
    let game = game_files(content, &names, settings)?;
    let root = work.join(&names.root);
    write(&root.join(names.game), &game, progress)?;
    write(&root, &extra, progress)?;
    let empty = match settings.target {
        Target::Friend => None,
        Target::Steam => Some("output"),
        Target::Epic => Some("cloud"),
    };
    if let Some(name) = empty {
        fs::create_dir(root.join(name))?;
    }

    progress.enter(Step::Test)?;
    let program = root.join(names.game).join(&names.program);
    let test = program::ask(&program, "--check", progress);
    progress.advance(1, 1)?;
    let test = expected.compare(test.ok_or(ExportError::Silent)?)?;

    if settings.target == Target::Friend {
        progress.enter(Step::Pack)?;
        let mut zip = NamedTempFile::new_in(work)?;
        archive::pack(zip.as_file_mut(), &names.root, &game, progress)?;
        zip.as_file().sync_all()?;
        progress.enter(Step::Verify)?;
        archive::verify(zip.reopen()?, &names.root, &game, progress)?;
        let bytes = zip.as_file().metadata()?.len();
        zip.persist_noclobber(&last).map_err(|e| e.error)?;
        return Ok((last, bytes, test));
    }
    progress.enter(Step::Verify)?;
    verify(&root.join(names.game), &game, progress)?;
    let bytes = game.iter().map(|(_, bytes)| bytes.len() as u64).sum();
    // A scanner can still hold the program that has just run.
    patiently(|| fs::rename(&root, &last))?;
    Ok((last, bytes, test))
}

/// Facts that the finished game must report about itself.
struct Expected {
    title: String,
    objects: usize,
    files: usize,
    outcome: Outcome,
}

impl Expected {
    fn of(content: &Content) -> Self {
        Self {
            title: content.title.clone(),
            objects: content.manifest.scene.entities().len(),
            files: content.assets.len(),
            outcome: content.trial.outcome,
        }
    }

    fn compare(self, test: SelfTest) -> Result<SelfTest, ExportError> {
        if let Some(reason) = test.error {
            return Err(ExportError::Test(reason));
        }
        let outcome = test.trial.as_ref().map(|t| t.outcome);
        // A slow computer can stop one of the two attempts early.
        let stopped = self.outcome == Outcome::Stopped || outcome == Some(Outcome::Stopped);
        let same = test.title == self.title
            && test.objects == self.objects
            && test.models + test.textures + test.sounds == self.files
            && (stopped || outcome == Some(self.outcome));
        if same {
            Ok(test)
        } else {
            Err(ExportError::Test(
                "It behaves differently from Play in the editor.".into(),
            ))
        }
    }
}

/// Everything that players receive.
fn game_files(content: Content, names: &Names, settings: &Settings) -> Result<Files, ExportError> {
    let manifest = serde_json::to_vec(&content.manifest).map_err(io::Error::from)?;
    let mut files = vec![
        (names.program.clone(), content.program),
        (format!("{DATA}/{MANIFEST}"), manifest),
    ];
    let assets = content.assets.into_iter();
    files.extend(assets.map(|(name, bytes)| (format!("{DATA}/{ASSETS}/{name}"), bytes)));
    if settings.target == Target::Friend {
        let scene = &content.manifest.scene;
        let keys = scene.alternate_keys();
        files.push(notes::friend(
            &content.title,
            &names.program,
            keys,
            settings.turkish,
        ));
    }
    files.push(("Licenses.txt".into(), notes::document(LICENSES)));
    Ok(files)
}

/// Scripts and instructions for the author, next to the player's files.
fn beside(title: &str, names: &Names, last: &Path, settings: &Settings) -> Files {
    match settings.target {
        Target::Friend => vec![],
        Target::Steam => {
            let scripts = steam::scripts(&names::plain(title), settings);
            scripts
                .into_iter()
                .flatten()
                .map(|(name, text)| (format!("scripts/{name}"), text.into_bytes()))
                .chain([notes::steam(title, &names.program, last, settings)])
                .collect()
        }
        Target::Epic => vec![notes::epic(title, &names.program, last, settings)],
    }
}

fn write(root: &Path, files: &Files, progress: &Progress) -> Result<(), ExportError> {
    fs::create_dir_all(root)?;
    for (n, (path, bytes)) in files.iter().enumerate() {
        progress.advance(n, files.len())?;
        let path = root.join(path);
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
        }
        fs::write(path, bytes)?;
    }
    Ok(())
}

/// The folder holds exactly the written files.
fn verify(root: &Path, files: &Files, progress: &Progress) -> Result<(), ExportError> {
    let mut count = 0;
    let mut folders = vec![root.to_owned()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder)? {
            let entry = entry?;
            if entry.file_type()?.is_dir() {
                folders.push(entry.path());
            } else {
                count += 1;
            }
        }
    }
    if count != files.len() {
        return Err(ExportError::Verify);
    }
    for (n, (path, bytes)) in files.iter().enumerate() {
        progress.advance(n, files.len())?;
        let read = project::read(&root.join(path), bytes.len());
        if read.as_ref() != Ok(bytes) {
            return Err(ExportError::Verify);
        }
    }
    Ok(())
}

/// A name that does not exist yet: “Kristal Avı.zip”, then “Kristal Avı 2.zip”.
fn free(folder: &Path, root: &str, target: Target) -> PathBuf {
    let (gap, end) = match target {
        Target::Friend => (" ", ".zip"),
        Target::Steam | Target::Epic => ("-", ""),
    };
    let first = folder.join(format!("{root}{end}"));
    std::iter::once(first)
        .chain((2_u32..).map(|n| folder.join(format!("{root}{gap}{n}{end}"))))
        .find(|path| fs::symlink_metadata(path).is_err())
        .unwrap_or_default()
}

fn patiently(mut work: impl FnMut() -> io::Result<()>) -> io::Result<()> {
    let mut result = work();
    for _ in 0..30 {
        match &result {
            Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
                sleep(Duration::from_millis(100));
                result = work();
            }
            _ => break,
        }
    }
    result
}

/// Remove the working folder, also when a scanner still reads the program in it.
fn remove(work: TempDir) {
    let path = work.path().to_owned();
    if work.close().is_err() {
        let _ = patiently(|| fs::remove_dir_all(&path));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    type Check = Result<(), Box<dyn std::error::Error>>;

    #[test]
    fn a_free_name_never_meets_an_existing_one() -> Check {
        let dir = tempfile::tempdir()?;
        let zip = |n| free(dir.path(), "Kristal Avı", n);
        assert_eq!(zip(Target::Friend), dir.path().join("Kristal Avı.zip"));
        fs::write(dir.path().join("Kristal Avı.zip"), b"old")?;
        fs::create_dir(dir.path().join("Kristal Avı 2.zip"))?;
        assert_eq!(zip(Target::Friend), dir.path().join("Kristal Avı 3.zip"));
        fs::create_dir(dir.path().join("Kristal Avı"))?;
        assert_eq!(zip(Target::Steam), dir.path().join("Kristal Avı-2"));
        Ok(())
    }

    #[test]
    fn stores_get_plain_names_and_friends_the_real_one() {
        let names = |target| {
            let names = Names::new("Kristal Avı", target);
            (names.root, names.program, names.game)
        };
        assert_eq!(
            names(Target::Friend),
            ("Kristal Avı".into(), "Kristal Avı.exe".into(), "")
        );
        assert_eq!(
            names(Target::Steam),
            (
                "Kristal-Avi-Steam".into(),
                "Kristal-Avi.exe".into(),
                "content"
            )
        );
        assert_eq!(
            names(Target::Epic),
            ("Kristal-Avi-Epic".into(), "Kristal-Avi.exe".into(), "build")
        );
    }

    #[test]
    fn a_written_folder_is_compared_file_by_file() -> Check {
        let dir = tempfile::tempdir()?;
        let progress = Progress::default();
        let files: Files = vec![
            ("Oyun.exe".into(), vec![1, 2, 3]),
            ("data/assets/a.glb".into(), vec![4]),
        ];
        write(dir.path(), &files, &progress)?;
        verify(dir.path(), &files, &progress)?;
        let fails = || {
            matches!(
                verify(dir.path(), &files, &progress),
                Err(ExportError::Verify)
            )
        };
        let extra = dir.path().join("data/log.txt");
        fs::write(&extra, b"")?;
        assert!(fails(), "a file that nobody asked for");
        fs::remove_file(extra)?;
        fs::write(dir.path().join("Oyun.exe"), [1, 2, 4])?;
        assert!(fails(), "changed content");
        Ok(())
    }

    #[test]
    fn the_finished_game_must_describe_the_same_game() {
        let expected = || Expected {
            title: "Kristal Avı".into(),
            objects: 25,
            files: 2,
            outcome: Outcome::Finished,
        };
        let answer = |outcome, objects| SelfTest {
            title: "Kristal Avı".into(),
            objects,
            models: 1,
            sounds: 1,
            trial: Some(rengine_game::trial::Trial {
                outcome,
                score: 4,
                goal: 4,
                seconds: 9,
                missed: vec![],
            }),
            ..SelfTest::default()
        };
        let good = |test| expected().compare(test).is_ok();
        assert!(good(answer(Outcome::Finished, 25)));
        assert!(good(answer(Outcome::Stopped, 25)), "a slow computer");
        assert!(!good(answer(Outcome::Unfinished, 25)));
        assert!(!good(answer(Outcome::Finished, 24)));
        assert!(!good(SelfTest {
            error: Some("damaged".into()),
            ..answer(Outcome::Finished, 25)
        }));
    }
}
