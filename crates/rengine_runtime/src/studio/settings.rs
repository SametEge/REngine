//! Separate local files for personal preferences and project defaults.

use std::{
    fs,
    io::{self, ErrorKind, Read},
    path::{Path, PathBuf},
};

use rengine_ui::{ProjectSettings, Settings, UserSettings};
use serde::{Serialize, de::DeserializeOwned};
use tempfile::NamedTempFile;

const MAX_BYTES: u64 = 16 * 1024;
// Custom limits live in the chat archive. The studio checks the actual limit
// after loading both files. Do not reject a valid larger deployment here.
const MAX_WINDOW: usize = 2_000_000;

fn user_path(root: &Path) -> PathBuf {
    root.join("settings/user.json")
}

fn project_path(root: &Path, project: &str) -> io::Result<PathBuf> {
    if !(1..=128).contains(&project.len())
        || !project
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
    {
        return Err(ErrorKind::InvalidInput.into());
    }
    Ok(root
        .join("settings/projects")
        .join(format!("{project}.json")))
}

/// Migrate legacy preferences only if the project file is known to be absent.
pub(super) fn project_exists(root: &Path, project: &str) -> bool {
    project_path(root, project)
        .and_then(|p| p.try_exists())
        .unwrap_or(true)
}

pub(crate) fn read<T: DeserializeOwned + Default>(path: &Path) -> io::Result<T> {
    let metadata = match fs::symlink_metadata(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(T::default()),
        result => result?,
    };
    if !metadata.is_file() {
        return Err(ErrorKind::InvalidInput.into());
    }
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_BYTES || bytes.trim_ascii_start().first() != Some(&b'{') {
        return Err(ErrorKind::InvalidData.into());
    }
    serde_json::from_slice(&bytes).map_err(|_| ErrorKind::InvalidData.into())
}

fn read_project(path: &Path) -> io::Result<ProjectSettings> {
    // The project file may be valid on its own even when the user's tool
    // policy has since changed in another project.
    let settings = Settings {
        user: UserSettings {
            allow_tools: false,
            ..Default::default()
        },
        project: read(path)?,
    };
    settings
        .validate(Some(MAX_WINDOW))
        .map_err(|_| ErrorKind::InvalidData)?;
    Ok(settings.project)
}

pub(super) fn load(root: &Path, project: &str) -> (Settings, Option<String>) {
    let user: io::Result<UserSettings> = read(&user_path(root));
    let project = project_path(root, project).and_then(|path| read_project(&path));
    let mut warning = match (user.is_err(), project.is_err()) {
        (true, true) => Some("Could not load user or project settings. Using defaults."),
        (true, false) => Some("Could not load user settings. Using user defaults."),
        (false, true) if user.as_ref().is_ok_and(|u| u.turkish) => {
            Some("Proje ayarları yüklenemedi. Varsayılan proje ayarları kullanılacak.")
        }
        (false, true) => Some("Could not load project settings. Using project defaults."),
        (false, false) => None,
    };
    let mut settings = Settings {
        user: user.unwrap_or_default(),
        project: project.unwrap_or_default(),
    };
    if settings.validate(Some(MAX_WINDOW)).is_err() {
        settings.project.effort = Default::default();
        warning.get_or_insert(if settings.user.turkish {
            "Araç tercihleri nedeniyle otomatik düşünme seçildi."
        } else {
            "Tool preferences require Auto reasoning. Using Auto."
        });
    }
    (settings, warning.map(String::from))
}

pub(crate) fn stage<T: Serialize>(
    path: &Path,
    previous: io::Result<T>,
    next: &T,
) -> io::Result<NamedTempFile> {
    let dir = path.parent().ok_or(ErrorKind::InvalidInput)?;
    fs::create_dir_all(dir)?;
    if path.try_exists()? && path.metadata()?.permissions().readonly() {
        return Err(ErrorKind::PermissionDenied.into());
    }
    if let Err(error) = previous {
        if error.kind() != ErrorKind::InvalidData {
            return Err(error);
        }
        // Keep the original bytes on explicit recovery, even for oversized files.
        let backup = path.with_extension(format!("invalid-{}.json", uuid::Uuid::new_v4()));
        fs::hard_link(path, backup)?;
    }
    let mut file = NamedTempFile::new_in(dir)?;
    serde_json::to_writer(file.as_file_mut(), next)?;
    file.as_file().sync_all()?;
    Ok(file)
}

pub(super) fn save(root: &Path, project: &str, settings: &Settings) -> Result<(), String> {
    settings.validate(Some(MAX_WINDOW))?;
    let write = || -> io::Result<()> {
        let user = user_path(root);
        let project = project_path(root, project)?;
        // Prepare both writes before atomically replacing either file.
        let project_temp = stage(&project, read_project(&project), &settings.project)?;
        let user_temp = stage(&user, read(&user), &settings.user)?;
        project_temp.persist(project)?;
        user_temp.persist(user)?;
        Ok(())
    };
    write().map_err(|_| {
        if settings.user.turkish {
            "Ayarlar kaydedilemedi. Yerel ayarlar klasörünü kontrol edin.".into()
        } else {
            "Could not save settings. Check the local settings directory.".into()
        }
    })
}

/// Save personal preferences while no project settings are involved.
pub(super) fn save_user(root: &Path, user: &UserSettings) -> io::Result<()> {
    let path = user_path(root);
    stage(&path, read(&path), user)?.persist(path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    type Test = Result<(), Box<dyn std::error::Error>>;

    #[test]
    fn personal_preferences_are_shared_but_project_defaults_are_isolated() -> Test {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let (mut a, warning) = load(root, "pine-ridge");
        assert_eq!(warning, None);
        assert!(!project_exists(root, "pine-ridge"));
        a.user.turkish = true;
        a.project.grid = false;
        a.project.reply = Some(512);
        save(root, "pine-ridge", &a)?;
        assert!(project_exists(root, "pine-ridge"));
        assert_eq!(load(root, "pine-ridge"), (a.clone(), None));
        let (mut b, warning) = load(root, "second");
        assert_eq!(warning, None);
        assert_eq!(b.user, a.user);
        assert_eq!(b.project, ProjectSettings::default());
        b.user.shortcuts = false;
        b.project.auto = false;
        save(root, "second", &b)?;
        assert_eq!(load(root, "second"), (b.clone(), None));
        a.user = b.user;
        assert_eq!(load(root, "pine-ridge"), (a, None));
        Ok(())
    }

    #[test]
    fn changing_tool_policy_in_another_project_only_resets_incompatible_effort() -> Test {
        use rengine_ai::provider::reasoning::Effort;
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let mut chat = Settings::default();
        chat.project.model = "gpt-5.4".into();
        chat.project.effort = Effort::High;
        chat.project.grid = false;
        chat.user.allow_tools = false;
        save(root, "chat", &chat)?;
        assert_eq!(load(root, "chat"), (chat.clone(), None));
        save(root, "tools", &Settings::default())?;
        let (recovered, warning) = load(root, "chat");
        assert!(warning.is_some());
        chat.user.allow_tools = true;
        chat.project.effort = Effort::Auto;
        assert_eq!(recovered, chat);
        Ok(())
    }

    #[test]
    fn bad_project_data_recovers_without_losing_user_preferences_or_original_bytes() -> Test {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let path = project_path(root, "a")?;
        let mut valid = Settings::default();
        valid.user.high_contrast = true;
        save(root, "a", &valid)?;
        let invalid = br#"{"model":"sk-sentinel"}"#;
        fs::write(&path, invalid)?;
        let (restored, warning) = load(root, "a");
        assert_eq!(restored, valid);
        assert!(warning.is_some_and(|w| !w.contains("sentinel")));
        assert_eq!(fs::read(&path)?, invalid);
        save(root, "a", &restored)?;
        assert_eq!(load(root, "a"), (valid, None));
        let files = fs::read_dir(root.join("settings/projects"))?;
        assert!(
            files
                .filter_map(Result::ok)
                .any(|f| { f.path() != path && fs::read(f.path()).is_ok_and(|v| v == invalid) })
        );
        Ok(())
    }

    #[test]
    fn invalid_settings_and_io_failures_do_not_replace_valid_files() -> Test {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let mut settings = Settings::default();
        save(root, "a", &settings)?;
        let initial = fs::read(project_path(root, "a")?)?;
        settings.project.percent = 0;
        assert!(save(root, "a", &settings).is_err());
        assert_eq!(fs::read(project_path(root, "a")?)?, initial);
        settings.project.percent = 42;
        assert!(save(root, "../escape", &settings).is_err());
        let user = user_path(root);
        fs::write(&user, vec![b' '; MAX_BYTES as usize + 1])?;
        assert!(load(root, "a").1.is_some());
        fs::remove_file(&user)?;
        fs::create_dir(&user)?;
        assert!(save(root, "a", &settings).is_err());
        assert_eq!(fs::read(project_path(root, "a")?)?, initial);
        Ok(())
    }
}
