//! The program around the editor window.
//!
//! ```text
//! rengine_editor [PROJECT]
//! ```
//!
//! `PROJECT` is the folder of a project or its `scene.json`. If this user has the editor open
//! already, that window comes to the front and opens the project, and the new process ends. The
//! exit code is 0, or 1 after a message about an error.
//!
//! These arguments are for the Setup program and for scripts. They open no window.
//!
//! | Argument | Answer | Exit code |
//! |---|---|---|
//! | `--version` | writes the name and the version | 0 |
//! | `--check` | can this computer draw the editor? Writes the name of the card | 0 card, 10 slow software drawing, 11 no, 12 the driver gave no answer. Another code means that the check itself failed |
//! | `--running` | is the editor of this user open? | 0 no, 20 yes |
//! | `--forget-accounts PRODUCT` | removes the keys of the product from Windows Credential Manager | 0, 1 not possible |
//! | `--forget-settings FOLDER` | deletes what the editor stored about the user in this profile folder, but no project | 0, 1 not everything, 20 the editor is open |
//!
//! An installed program has no console, so an error appears in a dialog. With the variable
//! `RENGINE_QUIET` it only goes to the error output.

#[cfg(windows)]
pub mod instance;
mod messages;
mod setup;

use std::{
    ffi::OsString,
    fmt,
    io::Write,
    panic::{AssertUnwindSafe, catch_unwind},
    path::{Path, PathBuf, absolute},
    process::ExitCode,
};

use messages::Cause;

/// Name and version for people.
const PRODUCT: &str = concat!("REngine ", env!("CARGO_PKG_VERSION"));

/// Run the program and return its exit code.
pub fn main() -> ExitCode {
    let arguments = || std::env::args_os().skip(1);
    setup::answer(arguments()).unwrap_or_else(|| edit(project(arguments())))
}

/// The first argument that is no option, as a path that another process understands too.
fn project(arguments: impl Iterator<Item = OsString>) -> Option<PathBuf> {
    let named = arguments
        .filter(|text| !text.is_empty() && !text.as_encoded_bytes().starts_with(b"-"))
        .map(PathBuf::from)
        .next()?;
    // Windows reads the end of "D:\Games\" as a quotation mark.
    let named = match named.to_str().and_then(|text| text.strip_suffix('"')) {
        Some(text) if cfg!(windows) => format!("{text}\\").into(),
        _ => named,
    };
    // Without the separator at the end, which only some programs add.
    Some(absolute(named).ok()?.components().collect())
}

fn edit(project: Option<PathBuf>) -> ExitCode {
    #[cfg(windows)]
    let seat = match rengine_runtime::profile().map(|p| instance::enter(&p, project.as_deref())) {
        Some(Ok(instance::Place::First(seat))) => Some(seat),
        Some(Ok(instance::Place::Shown)) => return ExitCode::SUCCESS,
        Some(Err(error @ instance::Error::Silent)) => return report(Cause::Silent, &error),
        // The project center tells that nothing can be stored in the profile.
        Some(Err(instance::Error::Folder(_))) | None => None,
    };
    #[cfg(windows)]
    let ready = |handle: rengine_runtime::Handle| {
        if let Some(seat) = &seat {
            // If this fails, only a later start notices it and tells the user.
            let _ = seat.listen(move |project| handle.show(project));
        }
    };
    #[cfg(not(windows))]
    let ready = drop;
    // Explorer cannot rename or delete the folder in which a program was started.
    let own = std::env::current_exe();
    if let Some(folder) = own.as_deref().ok().and_then(Path::parent) {
        let _ = std::env::set_current_dir(folder);
    }
    let result = catch_unwind(AssertUnwindSafe(|| rengine_runtime::run(project, ready)));
    // A message may stay on the screen. The next start does not have to wait for it.
    #[cfg(windows)]
    drop(seat);
    match result {
        Ok(Ok(())) => ExitCode::SUCCESS,
        Ok(Err(error)) => report(Cause::from(&error), &error),
        Err(payload) => report(Cause::Internal, &messages::panic_text(payload.as_ref())),
    }
}

/// Tell why the program ended. An installed program has no console for the reason.
fn report(cause: Cause, reason: &dyn fmt::Display) -> ExitCode {
    let _ = writeln!(std::io::stderr(), "REngine: {reason}");
    let text = cause.explain(reason);
    #[cfg(windows)]
    if std::env::var_os("RENGINE_QUIET").is_none() {
        rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Error)
            .set_title(PRODUCT)
            .set_description(text)
            .show();
    }
    #[cfg(not(windows))]
    let _ = writeln!(std::io::stderr(), "{text}");
    ExitCode::FAILURE
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(arguments: &[&str]) -> Option<PathBuf> {
        project(arguments.iter().map(OsString::from))
    }

    #[test]
    fn the_project_is_the_first_argument_that_is_no_option() -> std::io::Result<()> {
        assert_eq!(named(&[]), None);
        assert_eq!(named(&[""]), None);
        assert_eq!(named(&["--unknown", "-x"]), None);
        let here = std::env::current_dir()?;
        let game = here.join("Oyunlarım").join("Şehir & Köy");
        let text = game.to_str().unwrap_or_default();
        assert_eq!(named(&["--unknown", text, "second"]), Some(game.clone()));
        // Another process has another current folder, so the path is complete.
        assert_eq!(named(&["Kale"]), Some(here.join("Kale")));
        assert_eq!(
            named(&["Kale/scene.json"]),
            Some(here.join("Kale").join("scene.json"))
        );
        assert_eq!(named(&["."]), Some(here));
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn a_quoted_folder_with_a_separator_at_the_end_is_understood() {
        // What the program receives for "D:\Oyunlar\", D:\Oyunlar\ and "D:\".
        for (argument, folder) in [
            ("D:\\Oyunlar\"", "D:\\Oyunlar"),
            ("D:\\Oyunlar\\", "D:\\Oyunlar"),
            ("D:\"", "D:\\"),
            ("\\\\server\\share\\Kale", "\\\\server\\share\\Kale"),
        ] {
            let found = named(&[argument]).unwrap_or_default();
            assert_eq!(found.as_os_str(), folder, "{argument}");
        }
    }
}
