//! What a script, Windows or a trial asks from Setup.

use std::{ffi::OsString, path::PathBuf};

use crate::{error::SetupError, system::Product, text::Language};

/// Wishes from the command line. Without any, the window asks.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Arguments {
    /// Work without a window and answer with an exit code.
    pub quiet: bool,
    /// Remove the program instead of installing it.
    pub uninstall: bool,
    /// Tell the version and end.
    pub version: bool,
    /// Tell the arguments and end.
    pub help: bool,
    /// Program folder of a new installation.
    pub folder: Option<PathBuf>,
    /// Shortcut on the desktop. An update keeps what is there.
    pub desktop: Option<bool>,
    /// Entry in the menu of folders. An update keeps what is there.
    pub folder_menu: Option<bool>,
    /// Also delete settings, chats and saved accounts.
    pub delete_settings: bool,
    /// Also delete the projects in the usual folder.
    pub delete_projects: bool,
    /// Install although the computer cannot draw the editor.
    pub insist: bool,
    /// Language of the window, instead of the one of Windows.
    pub language: Option<Language>,
    /// File for a list of all steps.
    pub log: Option<PathBuf>,
    /// Another product name, for a trial beside the real program.
    pub product: Product,
}

/// Shown for `--help` and after a wrong argument.
pub const HELP: &str = "\
REngine-Setup.exe                 open the window
  --quiet                         work without a window, answer with an exit code
  --folder <path>                 program folder of a new installation
  --desktop-shortcut / --no-desktop-shortcut
  --folder-menu / --no-folder-menu
                                  \"Open with REngine\" in the menu of folders
  --ignore-graphics               install although no graphics card was found
  --uninstall                     remove the program, keep settings and projects
  --delete-settings               with --uninstall: also settings, chats and accounts
  --delete-projects               with --uninstall: also projects in the usual folder
  --language <tr|en>
  --log <file>                    write every step into a file
  --product <name>                another name, for a trial beside REngine
  --version

Exit codes: 0 done, 1 failed, 2 wrong argument, 3 stopped, 4 computer not suitable,
            5 REngine or another Setup is open, 6 a newer version is installed";

impl Arguments {
    /// Read the command line without the program name.
    pub fn read(words: impl IntoIterator<Item = OsString>) -> Result<Self, SetupError> {
        let mut this = Self::default();
        let mut words = words.into_iter();
        let wrong = |what: &OsString| SetupError::Argument(what.to_string_lossy().into_owned());
        while let Some(word) = words.next() {
            let mut value = || words.next().filter(|v| !v.is_empty()).ok_or(wrong(&word));
            match word.to_str() {
                Some("--quiet") => this.quiet = true,
                Some("--uninstall") => this.uninstall = true,
                Some("--version") => this.version = true,
                Some("--help" | "-h" | "/?") => this.help = true,
                Some("--desktop-shortcut") => this.desktop = Some(true),
                Some("--no-desktop-shortcut") => this.desktop = Some(false),
                Some("--folder-menu") => this.folder_menu = Some(true),
                Some("--no-folder-menu") => this.folder_menu = Some(false),
                Some("--delete-settings") => this.delete_settings = true,
                Some("--delete-projects") => this.delete_projects = true,
                Some("--ignore-graphics") => this.insist = true,
                Some("--folder") => this.folder = Some(value()?.into()),
                Some("--log") => this.log = Some(value()?.into()),
                Some("--language") => {
                    let value = value()?;
                    this.language = match value.to_str() {
                        Some("tr") => Some(Language::Turkish),
                        Some("en") => Some(Language::English),
                        _ => return Err(wrong(&value)),
                    };
                }
                Some("--product") => {
                    let value = value()?;
                    this.product = value
                        .to_str()
                        .and_then(Product::new)
                        .ok_or_else(|| wrong(&value))?;
                }
                _ => return Err(wrong(&word)),
            }
        }
        // Nobody should lose data because of a forgotten word.
        if (this.delete_settings || this.delete_projects) && !this.uninstall {
            return Err(SetupError::Argument(
                "--delete-… without --uninstall".into(),
            ));
        }
        Ok(this)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(words: &[&str]) -> Result<Arguments, SetupError> {
        Arguments::read(words.iter().map(OsString::from))
    }

    #[test]
    fn every_documented_argument_is_understood() -> Result<(), SetupError> {
        assert_eq!(read(&[])?, Arguments::default());
        let all = read(&[
            "--quiet",
            "--folder",
            r"D:\Oyun Motoru",
            "--desktop-shortcut",
            "--no-folder-menu",
            "--ignore-graphics",
            "--uninstall",
            "--delete-settings",
            "--delete-projects",
            "--language",
            "tr",
            "--log",
            "kayıt.txt",
            "--product",
            "REngine-Deneme",
            "--version",
        ])?;
        assert_eq!(
            all,
            Arguments {
                quiet: true,
                uninstall: true,
                version: true,
                help: false,
                folder: Some(r"D:\Oyun Motoru".into()),
                desktop: Some(true),
                folder_menu: Some(false),
                delete_settings: true,
                delete_projects: true,
                insist: true,
                language: Some(Language::Turkish),
                log: Some("kayıt.txt".into()),
                product: Product::new("REngine-Deneme").unwrap_or_default(),
            }
        );
        assert!(read(&["/?"])?.help);
        // The help names each of them.
        for word in [
            "--quiet",
            "--folder",
            "--desktop-shortcut",
            "--no-desktop-shortcut",
            "--folder-menu",
            "--no-folder-menu",
            "--ignore-graphics",
            "--uninstall",
            "--delete-settings",
            "--delete-projects",
            "--language",
            "--log",
            "--product",
            "--version",
        ] {
            assert!(HELP.contains(word), "{word}");
        }
        Ok(())
    }

    #[test]
    fn a_wrong_word_is_named() {
        for (words, expected) in [
            (&["--silent"][..], "--silent"),
            (&["C:\\Oyun"], "C:\\Oyun"),
            (&["--folder"], "--folder"),
            (&["--log", ""], "--log"),
            (&["--language", "de"], "de"),
            (&["--product", "a b"], "a b"),
            (&["--delete-projects"], "--delete-… without --uninstall"),
            (
                &["--quiet", "--delete-settings"],
                "--delete-… without --uninstall",
            ),
        ] {
            let result = read(words);
            assert!(
                matches!(&result, Err(SetupError::Argument(what)) if what == expected),
                "{words:?} {result:?}"
            );
        }
    }
}
