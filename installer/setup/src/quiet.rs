//! Setup without a window, for scripts and for programs that manage other programs.

use std::{sync::mpsc::Receiver, time::Duration};

use crate::session::{Kind, Page, Session};

/// Do what the arguments ask for and return the exit code. `woken` hears every progress.
///
/// The way is the same as in the window: a missing program is installed, an older one updated and
/// the same one repaired.
pub fn run(session: &mut Session, woken: &Receiver<()>) -> u8 {
    match session.page {
        Page::Install => session.install(Kind::Install),
        Page::Update => session.install(Kind::Update),
        Page::Maintain => session.install(Kind::Repair),
        // The words --delete-settings and --delete-projects are the separate choice here.
        Page::Remove => session.remove(true),
        _ => {}
    }
    while session.progress().is_some() {
        let _ = woken.recv_timeout(Duration::from_secs(1));
        session.poll();
    }
    match (&session.page, &session.folder_problem) {
        (Page::Install, Some(problem)) => problem.code(),
        _ => session.code(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{install::tests::Desk, session::tests::session, system::EDITOR};
    use std::{error::Error, fs, sync::mpsc::channel};

    /// Run Setup with these words and return its exit code.
    fn quiet(desk: &Desk, words: &[&str], version: Option<&str>) -> Result<u8, Box<dyn Error>> {
        let (_, woken) = channel();
        Ok(run(&mut session(desk, words, version)?, &woken))
    }

    #[test]
    fn a_whole_life_without_a_window() -> Result<(), Box<dyn Error>> {
        let desk = Desk::new()?;
        let editor = desk.folder.join(EDITOR);
        assert_eq!(quiet(&desk, &["--uninstall"], None)?, 1, "nothing is here");
        assert_eq!(quiet(&desk, &["--no-desktop-shortcut"], Some("1.0.0"))?, 0);
        assert_eq!(fs::read_to_string(&editor)?, "editor 1");
        assert_eq!(desk.link(&desk.places.desktop), None);
        fs::write(&editor, "broken")?;
        assert_eq!(quiet(&desk, &[], Some("1.0.0"))?, 0, "repair");
        assert_eq!(fs::read_to_string(&editor)?, "editor 1");
        assert_eq!(
            quiet(&desk, &["--folder-menu"], Some("1.2.0"))?,
            0,
            "update"
        );
        assert_eq!(fs::read_to_string(&editor)?, "other editor");
        assert_eq!(quiet(&desk, &[], Some("1.0.0"))?, 6, "older");
        assert_eq!(quiet(&desk, &["--uninstall"], None)?, 0);
        assert!(!desk.folder.exists());
        Ok(())
    }

    #[test]
    fn personal_data_goes_only_with_its_word() -> Result<(), Box<dyn Error>> {
        let desk = Desk::new()?;
        let project = desk.places.projects().join("Araba");
        fs::create_dir_all(&project)?;
        fs::write(project.join("scene.json"), "{}")?;
        for (words, exists) in [
            (&["--uninstall"][..], true),
            (&["--uninstall", "--delete-settings"], true),
            (&["--uninstall", "--delete-projects"], false),
        ] {
            assert_eq!(quiet(&desk, &[], Some("1.0.0"))?, 0);
            assert_eq!(quiet(&desk, words, None)?, 0, "{words:?}");
            assert_eq!(project.exists(), exists, "{words:?}");
        }
        Ok(())
    }

    #[test]
    fn a_wrong_folder_or_a_missing_card_ends_with_its_own_code() -> Result<(), Box<dyn Error>> {
        let desk = Desk::new()?;
        let data = desk.places.data();
        let words = ["--folder", data.to_str().unwrap_or_default()];
        assert_eq!(quiet(&desk, &words, Some("1.0.0"))?, 1);
        assert!(!data.exists());
        assert_eq!(quiet(&desk, &[], None)?, 1, "nothing inside");
        desk.system.state().answers.insert("--check", 11);
        assert_eq!(quiet(&desk, &[], Some("1.0.0"))?, 4);
        assert!(!desk.folder.exists());
        assert_eq!(quiet(&desk, &["--ignore-graphics"], Some("1.0.0"))?, 0);
        assert!(desk.folder.exists());
        Ok(())
    }
}
