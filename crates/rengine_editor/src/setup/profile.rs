//! What leaves with the personal settings. The projects never do.

use std::{fs, io, path::Path, process::ExitCode};

use rengine_runtime::PERSONAL;
use sha2::{Digest, Sha256};

use crate::instance::{self, FOLDER, Seat};

/// Exit code while the editor is open.
const OPEN: u8 = 20;
/// Name of the profile folder. Nothing is deleted in a folder with another name.
const NAME: &str = "REngine";

/// Whether the editor of this user is open.
pub(super) fn running() -> ExitCode {
    let open = rengine_runtime::profile().is_some_and(|p| instance::is_open(&p));
    ExitCode::from(if open { OPEN } else { 0 })
}

/// Delete what the editor stored about the user in `profile`. Everything else stays there.
pub(super) fn forget(profile: &Path) -> ExitCode {
    let named = profile
        .file_name()
        .is_some_and(|name| name.eq_ignore_ascii_case(NAME));
    if !named || !profile.is_absolute() {
        return ExitCode::FAILURE;
    }
    if !profile.exists() {
        return ExitCode::SUCCESS;
    }
    // An editor that starts now waits, and finds an empty profile afterwards.
    let seat = match Seat::take(profile) {
        Ok(Some(seat)) => seat,
        Ok(None) => return ExitCode::from(OPEN),
        Err(_) => return ExitCode::FAILURE,
    };
    let mut done = forget_codex(profile);
    for name in PERSONAL.into_iter().filter(|name| *name != FOLDER) {
        done &= remove(&profile.join(name));
    }
    drop(seat);
    done &= remove(&profile.join(FOLDER));
    // These two only disappear if they are empty.
    let _ = fs::remove_dir(profile.join("Projeler"));
    let _ = fs::remove_dir(profile);
    super::finished(done)
}

/// Delete a file or folder. A link is deleted, but not what it leads to.
fn remove(path: &Path) -> bool {
    match fs::symlink_metadata(path) {
        Err(error) => error.kind() == io::ErrorKind::NotFound,
        Ok(meta) if meta.is_dir() => fs::remove_dir_all(path).is_ok(),
        Ok(_) => fs::remove_file(path)
            .or_else(|_| fs::remove_dir(path))
            .is_ok(),
    }
}

/// Remove the sign-ins that Codex keeps for the accounts in this profile.
fn forget_codex(profile: &Path) -> bool {
    let Ok(homes) = fs::read_dir(profile.join("accounts").join("codex")) else {
        return true;
    };
    let marks: Vec<_> = homes.flatten().map(|h| codex_mark(&h.path())).collect();
    marks.is_empty()
        || super::forget(r"^(cli|secrets)\|", |target| {
            marks.iter().any(|mark| target.contains(mark))
        })
        .is_ok()
}

/// Codex names its keys after the folder of the account, see `compute_store_key` in its source.
/// Every account of the editor has a folder of its own, so this part of the name is unique.
fn codex_mark(home: &Path) -> String {
    let home = fs::canonicalize(home).unwrap_or_else(|_| home.to_owned());
    let digest = Sha256::digest(home.to_string_lossy().as_bytes());
    let start: String = digest.iter().take(8).map(|b| format!("{b:02x}")).collect();
    format!("|{start}.")
}

#[cfg(test)]
mod tests {
    use super::super::tests::{keep, settle};
    use super::*;
    use std::path::PathBuf;

    type Check = Result<(), Box<dyn std::error::Error>>;

    /// A profile with every known name and a project in the usual place.
    fn filled(dir: &Path) -> io::Result<(PathBuf, PathBuf)> {
        let profile = dir.join(NAME);
        for name in PERSONAL {
            let place = profile.join(name);
            let (folder, file) = if name.contains('.') {
                (profile.clone(), place)
            } else {
                (place.join("deep"), place.join("deep").join("a.json"))
            };
            fs::create_dir_all(folder)?;
            fs::write(file, b"{}")?;
        }
        let project = profile.join("Projeler").join("Kale");
        fs::create_dir_all(project.join("assets"))?;
        fs::write(project.join("scene.json"), b"mine")?;
        Ok((profile, project))
    }

    #[test]
    fn settings_disappear_and_projects_stay() -> Check {
        let dir = tempfile::tempdir()?;
        let (profile, project) = filled(dir.path())?;
        // Neither a file of the user nor a project at an unusual place is touched.
        fs::write(profile.join("notes.txt"), b"mine")?;
        let other = profile.join("Oyunum");
        fs::create_dir(&other)?;
        fs::write(other.join("scene.json"), b"mine")?;
        // The second time there is nothing left to do.
        for _ in 0..2 {
            assert_eq!(forget(&profile), ExitCode::SUCCESS);
            let mut left = fs::read_dir(&profile)?
                .map(|entry| entry.map(|e| e.file_name()))
                .collect::<io::Result<Vec<_>>>()?;
            left.sort();
            assert_eq!(left, ["Oyunum", "Projeler", "notes.txt"]);
            for kept in [&project, &other] {
                assert_eq!(fs::read(kept.join("scene.json"))?, b"mine");
            }
        }
        Ok(())
    }

    #[test]
    fn a_profile_without_projects_disappears_completely() -> Check {
        let dir = tempfile::tempdir()?;
        let (profile, project) = filled(dir.path())?;
        fs::remove_dir_all(project)?;
        assert_eq!(forget(&profile), ExitCode::SUCCESS);
        assert!(!profile.exists());
        assert_eq!(forget(&profile), ExitCode::SUCCESS);
        assert_eq!(fs::read_dir(dir.path())?.count(), 0);
        Ok(())
    }

    #[test]
    fn a_link_is_removed_without_what_it_leads_to() -> Check {
        let dir = tempfile::tempdir()?;
        let (profile, _) = filled(dir.path())?;
        // A user who moved the chats to another drive has such a link.
        let elsewhere = dir.path().join("elsewhere");
        fs::rename(profile.join("chat"), &elsewhere)?;
        let made = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .args([profile.join("chat"), elsewhere.clone()])
            .output()?;
        assert!(made.status.success(), "{made:?}");
        assert!(profile.join("chat").join("deep").exists());
        assert_eq!(forget(&profile), ExitCode::SUCCESS);
        assert!(fs::symlink_metadata(profile.join("chat")).is_err());
        assert!(elsewhere.join("deep").join("a.json").exists());
        Ok(())
    }

    #[test]
    fn an_open_editor_and_a_wrong_folder_keep_everything() -> Check {
        let dir = tempfile::tempdir()?;
        let (profile, _) = filled(dir.path())?;
        let seat = Seat::take(&profile)?.ok_or("the place is taken")?;
        assert_eq!(forget(&profile), ExitCode::from(OPEN));
        drop(seat);
        for wrong in ["", NAME, "C:", r"C:\", r"C:\Windows\.."] {
            assert_eq!(forget(Path::new(wrong)), ExitCode::FAILURE, "{wrong}");
        }
        assert_eq!(forget(dir.path()), ExitCode::FAILURE);
        for name in PERSONAL {
            assert!(profile.join(name).exists(), "{name}");
        }
        Ok(())
    }

    #[test]
    fn a_file_in_use_is_reported() -> Check {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = tempfile::tempdir()?;
        let (profile, _) = filled(dir.path())?;
        let used = profile.join("settings").join("deep").join("a.json");
        // No sharing at all, as a program for backups may open it.
        let held = fs::File::options().read(true).share_mode(0).open(&used)?;
        assert_eq!(forget(&profile), ExitCode::FAILURE);
        assert!(used.exists() && !profile.join("chat").exists());
        drop(held);
        assert_eq!(forget(&profile), ExitCode::SUCCESS);
        assert!(!used.exists());
        Ok(())
    }

    #[test]
    fn a_codex_account_is_found_by_its_folder() {
        // A missing folder is used as written. Another program made this digest.
        let mark = codex_mark(Path::new("/rengine/accounts/codex/example"));
        assert_eq!(mark, "|64fb4e366c6aed57.");
        assert!(format!("cli{mark}Codex Auth").contains(&mark));
        assert_ne!(mark, codex_mark(Path::new("/rengine/accounts/codex/other")));
    }

    #[test]
    #[ignore = "writes entries of its own to Windows Credential Manager"]
    fn a_codex_sign_in_leaves_with_its_profile() -> Check {
        let dir = tempfile::tempdir()?;
        let profile = dir.path().join(NAME);
        let home = |name: &str| profile.join("accounts").join("codex").join(name);
        fs::create_dir_all(home("one"))?;
        fs::create_dir_all(home("two"))?;
        let entry = |kind: &str, mark: &str, service: &str| {
            let user = format!("{kind}{}", mark.trim_end_matches('.'));
            keyring::Entry::new(service, &user)
        };
        let entries = [
            entry("cli", &codex_mark(&home("one")), "Codex Auth")?,
            entry("secrets", &codex_mark(&home("two")), "codex")?,
            // The same account in another profile belongs to somebody else.
            entry("cli", &codex_mark(&dir.path().join("one")), "Codex Auth")?,
        ];
        for entry in &entries {
            keep(entry)?;
        }
        let code = forget(&profile);
        settle();
        let left: Vec<_> = entries.iter().map(|e| e.get_secret().is_ok()).collect();
        for entry in &entries {
            let _ = entry.delete_credential();
        }
        assert_eq!(code, ExitCode::SUCCESS);
        assert_eq!(left, [false, false, true]);
        assert!(!profile.exists());
        Ok(())
    }
}
