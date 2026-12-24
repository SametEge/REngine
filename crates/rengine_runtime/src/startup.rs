//! What reaches the editor from outside its window: the folder of the user, the project named at
//! the start, and later starts while the window is open.

use std::path::PathBuf;

use tokio::sync::oneshot;
use winit::event_loop::EventLoopProxy;

use crate::application::UserEvent;

/// Every name that the editor uses directly in [`profile`], beside the folder for new projects.
///
/// The Setup program deletes exactly these after a separate question. Add a new name here.
pub const PERSONAL: [&str; 10] = [
    "accounts",
    "bridge",
    "characters",
    "chat",
    "recent.json",
    "recent.lock",
    "rooms",
    "running",
    "settings",
    "skills",
];

/// Folder with the settings, the chats and the new projects of this user.
///
/// `None` if the system names neither a data folder nor a home folder.
#[must_use]
pub fn profile() -> Option<PathBuf> {
    locate(
        |name| std::env::var_os(name).map(PathBuf::from),
        std::env::home_dir(),
    )
}

/// A program that starts the editor may pass on an empty environment. The home folder still
/// leads to the usual place then. A relative path would depend on the folder of the start.
fn locate(variable: impl Fn(&str) -> Option<PathBuf>, home: Option<PathBuf>) -> Option<PathBuf> {
    let usual: &[&str] = if cfg!(windows) {
        &["AppData", "Local"]
    } else {
        &[".local", "share"]
    };
    ["LOCALAPPDATA", "XDG_DATA_HOME"]
        .into_iter()
        .filter_map(variable)
        .chain(home.map(|home| usual.iter().fold(home, |path, name| path.join(name))))
        .find(|path| path.is_absolute())
        .map(|path| path.join("REngine"))
}

/// Whether a new profile starts in Turkish. The language of the system decides, and without an
/// answer the first language of the editor.
pub(crate) fn turkish(locale: Option<&str>) -> bool {
    locale.is_none_or(|name| {
        name.split(['-', '_', '.'])
            .next()
            .is_some_and(|language| language.eq_ignore_ascii_case("tr"))
    })
}

/// A project named outside the window, a later start, or both.
pub(crate) struct Arrival {
    pub project: Option<PathBuf>,
    /// Told once the window is in front. The first start has its window there already.
    pub shown: Option<oneshot::Sender<()>>,
}

/// Reaches the open editor from another thread.
pub struct Handle(pub(crate) EventLoopProxy<UserEvent>);

impl Handle {
    /// Bring the window to the front and open `project` there. Unsaved work is asked about first.
    ///
    /// The result is `false` if the editor is closing and did not react.
    pub fn show(&self, project: Option<PathBuf>) -> impl Future<Output = bool> + Send + use<> {
        let (answer, shown) = oneshot::channel();
        let arrival = Arrival {
            project,
            shown: Some(answer),
        };
        let sent = self.0.send_event(UserEvent::Arrive(arrival)).is_ok();
        async move { sent && shown.await.is_ok() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOME: &str = if cfg!(windows) {
        r"C:\Users\Ada"
    } else {
        "/home/ada"
    };

    #[test]
    fn the_profile_is_found_without_the_usual_variables() {
        let home = PathBuf::from(HOME);
        let usual = if cfg!(windows) {
            home.join("AppData").join("Local")
        } else {
            home.join(".local").join("share")
        };
        let moved = home.join("Veri");
        let named = |wanted: &'static str, value: PathBuf| {
            move |name: &str| (name == wanted).then(|| value.clone())
        };
        for wanted in ["LOCALAPPDATA", "XDG_DATA_HOME"] {
            assert_eq!(
                locate(named(wanted, moved.clone()), Some(home.clone())),
                Some(moved.join("REngine"))
            );
        }
        assert_eq!(
            locate(|_| None, Some(home.clone())),
            Some(usual.join("REngine"))
        );
        // Nothing is ever stored below the folder in which the program happens to start.
        for relative in ["", "Veri", "./Veri"] {
            assert_eq!(
                locate(named("LOCALAPPDATA", relative.into()), Some(home.clone())),
                Some(usual.join("REngine"))
            );
            assert_eq!(locate(|_| None, Some(relative.into())), None);
        }
        assert_eq!(locate(|_| None, None), None);
    }

    #[test]
    fn a_new_profile_speaks_the_language_of_the_system() {
        for name in ["tr-TR", "tr", "TR", "tr_CY.UTF-8"] {
            assert!(turkish(Some(name)), "{name}");
        }
        for name in ["en-US", "de-DE", "az-Latn-AZ", "trv-TW", ""] {
            assert!(!turkish(Some(name)), "{name}");
        }
        assert!(turkish(None));
    }
}
