//! Results of the checks before an export. The texts are English. The editor translates the
//! same values, so a new result cannot be forgotten there.

use std::fmt;

use rengine_core::Kind;

use crate::{Settings, Target};

/// Part of the game that a result belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Area {
    /// The saved document.
    Project,
    /// The scene that opens first.
    StartScene,
    /// Files of models, textures and sounds.
    Assets,
    /// References from objects to files.
    Links,
    /// The scripted attempt to win.
    Play,
    /// The program that runs the game elsewhere.
    Program,
    /// Keys, passwords and private paths.
    Secrets,
    /// Settings of a store.
    Store,
}

/// Type of a key that must not leave the computer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Secret {
    /// Paid or personal key of an online service.
    Service,
    /// Sign-in or access token.
    Token,
    /// Private half of a key pair.
    Private,
}

/// Weight of a result.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    /// The export stops until this is fixed.
    Blocker,
    /// The game works, but the author should know this.
    Warning,
    /// Checked and in order.
    Passed,
}

/// One result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Issue {
    /// The folder or `scene.json` is gone.
    ProjectMissing,
    /// `scene.json` cannot be read.
    ProjectDamaged,
    /// No visible object in the start scene.
    EmptyStart(String),
    /// The start scene and its number of visible objects.
    StartScene(String, usize),
    /// Scenes that the game cannot reach.
    OtherScenes(Vec<String>),
    /// A used file does not exist: its name and the objects that need it.
    AssetMissing(String, Vec<String>),
    /// A used file is not the one that was imported.
    AssetChanged(String, Vec<String>),
    /// Number and total size of the used files.
    Assets(usize, u64),
    /// Objects that refer to a catalog entry of this type, which no longer exists.
    BrokenLink(Kind, Vec<String>),
    /// Every reference has its file.
    Links,
    /// The rules stopped with this message.
    CannotStart(String),
    /// Nothing reacts to the keys.
    NobodyToControl,
    /// Only the first of several players or characters is controlled.
    SeveralPlayers(String, usize),
    /// The scene has a player but no way to win.
    Goalless,
    /// Collected and possible points, and the goals without a known route.
    Unfinished(u32, u32, Vec<String>),
    /// The scripted attempt took too long.
    TrialStopped,
    /// Collected and possible points, and the seconds that it took.
    Finished(u32, u32, u32),
    /// The imported character walks.
    CharacterWalks,
    /// The imported character cannot leave its place.
    CharacterStuck,
    /// The player program is not installed next to the editor.
    ProgramMissing,
    /// The player program does not start or belongs to another version.
    ProgramUnusable,
    /// The player program needs a library that a new Windows does not have.
    ForeignLibrary(String),
    /// The player program was built for work on the engine.
    DevelopmentProgram,
    /// The program needs nothing else.
    Program,
    /// Windows warns about programs without a signature from the internet.
    Unsigned,
    /// A file holds something that looks like a key.
    Secret(String, Secret),
    /// A file holds a folder path of a computer.
    LocalPath(String),
    /// A photo holds the place where it was taken.
    PhotoPlace(String),
    /// Nothing private was found.
    NoSecrets,
    /// Not a valid App ID.
    SteamApp,
    /// Not a valid Depot ID.
    SteamDepot,
    /// Both numbers are the same.
    SteamSameId,
    /// An identifier with characters that Epic does not use.
    EpicId(&'static str),
    /// Identifiers that are still empty in the instructions.
    EpicLater(Vec<&'static str>),
    /// Not a valid version text.
    Version,
    /// The store settings are complete.
    Store,
}

impl Issue {
    /// How serious the result is.
    pub fn level(&self) -> Level {
        use Issue::*;
        match self {
            ProjectMissing | ProjectDamaged | EmptyStart(_) | AssetMissing(..)
            | AssetChanged(..) | BrokenLink(..) | CannotStart(_) | ProgramMissing
            | ProgramUnusable | ForeignLibrary(_) | Secret(..) | SteamApp | SteamDepot
            | EpicId(_) | Version => Level::Blocker,
            OtherScenes(_) | NobodyToControl | SeveralPlayers(..) | Goalless | Unfinished(..)
            | TrialStopped | CharacterStuck | DevelopmentProgram | Unsigned | LocalPath(_)
            | PhotoPlace(_) | SteamSameId | EpicLater(_) => Level::Warning,
            StartScene(..) | Assets(..) | Links | Finished(..) | CharacterWalks | Program
            | NoSecrets | Store => Level::Passed,
        }
    }

    /// What the result is about.
    pub fn area(&self) -> Area {
        use Issue::*;
        match self {
            ProjectMissing | ProjectDamaged => Area::Project,
            EmptyStart(_) | StartScene(..) | OtherScenes(_) => Area::StartScene,
            AssetMissing(..) | AssetChanged(..) | Assets(..) => Area::Assets,
            BrokenLink(..) | Links => Area::Links,
            CannotStart(_) | NobodyToControl | SeveralPlayers(..) | Goalless | Unfinished(..)
            | TrialStopped | Finished(..) | CharacterWalks | CharacterStuck => Area::Play,
            ProgramMissing | ProgramUnusable | ForeignLibrary(_) | DevelopmentProgram | Program
            | Unsigned => Area::Program,
            Secret(..) | LocalPath(_) | PhotoPlace(_) | NoSecrets => Area::Secrets,
            SteamApp | SteamDepot | SteamSameId | EpicId(_) | EpicLater(_) | Version | Store => {
                Area::Store
            }
        }
    }
}

/// A few names, and how many more there are.
pub fn listed(names: &[String], more: impl Fn(usize) -> String) -> String {
    const SHOWN: usize = 4;
    let mut text = names
        .iter()
        .take(SHOWN)
        .cloned()
        .collect::<Vec<_>>()
        .join(", ");
    if names.len() > SHOWN {
        text.push_str(&more(names.len() - SHOWN));
    }
    text
}

/// A file size in words.
pub fn size(bytes: u64) -> String {
    let megabytes = bytes as f64 / f64::from(1 << 20);
    match megabytes {
        m if m >= 100. => format!("{m:.0} MB"),
        m if m >= 0.1 => format!("{m:.1} MB"),
        _ => format!("{} KB", bytes.div_ceil(1024)),
    }
}

impl fmt::Display for Issue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let list = |names: &[String]| listed(names, |n| format!(" and {n} more"));
        match self {
            Self::ProjectMissing => write!(
                f,
                "The project folder or scene.json is missing. Open the project again from its new place."
            ),
            Self::ProjectDamaged => write!(
                f,
                "scene.json is damaged or was made by a newer version of REngine."
            ),
            Self::EmptyStart(scene) => write!(
                f,
                "The start scene “{scene}” is empty. Add objects, or choose another start scene in the Scene panel."
            ),
            Self::StartScene(scene, 1) => {
                write!(f, "The game starts in “{scene}” with 1 visible object.")
            }
            Self::StartScene(scene, count) => write!(
                f,
                "The game starts in “{scene}” with {count} visible objects."
            ),
            Self::OtherScenes(names) => write!(
                f,
                "Only the start scene is part of the game. Not included: {}.",
                list(names)
            ),
            Self::AssetMissing(name, objects) => write!(
                f,
                "The file of “{name}” is missing from the project folder. Import it again. Used by: {}.",
                list(objects)
            ),
            Self::AssetChanged(name, objects) => write!(
                f,
                "The file of “{name}” is damaged or was changed outside REngine. Import it again. Used by: {}.",
                list(objects)
            ),
            Self::Assets(0, _) => write!(
                f,
                "The scene needs no imported files. Unused project files stay out."
            ),
            Self::Assets(count, bytes) => write!(
                f,
                "Used files found and undamaged: {count} ({}). Unused project files stay out.",
                size(*bytes)
            ),
            Self::BrokenLink(kind, objects) => write!(
                f,
                "The {} of these objects is no longer in the project: {}. Choose another one.",
                match kind {
                    Kind::Model => "model",
                    Kind::Texture => "texture",
                    Kind::Audio => "sound",
                },
                list(objects)
            ),
            Self::Links => write!(f, "Every object finds its model, texture and sound."),
            Self::CannotStart(reason) => write!(f, "The game does not start: {reason}"),
            Self::NobodyToControl => write!(
                f,
                "The scene has no player. People can only look around. Add a player or an imported character."
            ),
            Self::SeveralPlayers(name, count) => write!(
                f,
                "The scene has {count} players. Only “{name}” is controlled."
            ),
            Self::Goalless => write!(
                f,
                "There is nothing to collect and no finish, so the game cannot be won."
            ),
            Self::Unfinished(score, goal, missed) => write!(
                f,
                "The automatic Play test reached {score} of {goal} points and found no way to: {}. Try this route yourself.",
                list(missed)
            ),
            Self::TrialStopped => write!(
                f,
                "The scene is too large for the automatic Play test. Play it once from start to end yourself."
            ),
            Self::Finished(_, 0, seconds) => write!(
                f,
                "The automatic Play test reached the finish in {seconds} s of play."
            ),
            Self::Finished(score, goal, seconds) => write!(
                f,
                "The automatic Play test won with {score} / {goal} points in {seconds} s of play."
            ),
            Self::CharacterWalks => write!(f, "The automatic Play test moved the character."),
            Self::CharacterStuck => write!(
                f,
                "The character cannot leave its start. Move it away from walls and other objects."
            ),
            Self::ProgramMissing => write!(
                f,
                "The player program rengine_player is missing next to the editor. Install REngine again."
            ),
            Self::ProgramUnusable => write!(
                f,
                "The player program rengine_player does not belong to this version. Install REngine again."
            ),
            Self::ForeignLibrary(name) => write!(
                f,
                "The player program needs {name}, which a new Windows does not have."
            ),
            Self::DevelopmentProgram => write!(
                f,
                "This is a development build of the player. The game is larger and slower than with a finished REngine."
            ),
            Self::Program => write!(
                f,
                "The game runs on 64-bit Windows 10 and 11 without an installation, account or connection."
            ),
            Self::Unsigned => write!(
                f,
                "The program has no paid signature. Windows can warn once on another computer: More info, then Run anyway."
            ),
            Self::Secret(file, kind) => write!(
                f,
                "“{file}” contains what looks like {}. Remove it before you share the game.",
                match kind {
                    Secret::Service => "the key of an online service",
                    Secret::Token => "an access token",
                    Secret::Private => "a private key",
                }
            ),
            Self::LocalPath(file) => write!(
                f,
                "“{file}” contains a folder path of a computer, possibly with a user name."
            ),
            Self::PhotoPlace(file) => write!(
                f,
                "The photo “{file}” contains the place where it was taken. Save it without location data and import it again."
            ),
            Self::NoSecrets => write!(f, "No keys, passwords or account data in the game files."),
            Self::SteamApp => write!(
                f,
                "Enter the App ID of your game. It is a number from the Steamworks page of the app."
            ),
            Self::SteamDepot => write!(
                f,
                "Enter the Depot ID. It is a number from Steamworks under SteamPipe, Depots."
            ),
            Self::SteamSameId => write!(
                f,
                "App ID and Depot ID are the same. A first depot usually has the next number. Compare it with the Depots page."
            ),
            Self::EpicId(name) => write!(
                f,
                "The {name} may only contain letters, digits, hyphens and underscores."
            ),
            Self::EpicLater(names) => write!(
                f,
                "Still to be filled in inside the instructions: {}.",
                names.join(", ")
            ),
            Self::Version => write!(
                f,
                "The version needs 1–100 characters without spaces: letters, digits and . + - _"
            ),
            Self::Store => write!(f, "The store settings are complete."),
        }
    }
}

/// All results of one check, the most serious first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// Results by weight, then by area.
    pub issues: Vec<Issue>,
}

impl Report {
    pub(crate) fn new(mut issues: Vec<Issue>) -> Self {
        issues.sort_by_key(|issue| (issue.level(), issue.area()));
        Self { issues }
    }

    /// Something must be fixed before the export.
    pub fn blocked(&self) -> bool {
        self.of(Level::Blocker).next().is_some()
    }

    /// Results of one weight.
    pub fn of(&self, level: Level) -> impl Iterator<Item = &Issue> {
        self.issues.iter().filter(move |i| i.level() == level)
    }

    /// The whole text that an optional AI review may receive, for the author to read before
    /// anything is sent. It holds the target and the results with their names of scenes,
    /// objects and files, but no content of a file, no found key, no folder and no number of
    /// a store account.
    pub fn outline(&self, settings: &Settings) -> String {
        let target = match settings.target {
            Target::Friend => "a portable ZIP file for a friend",
            Target::Steam => "Steam, uploaded later by hand with SteamPipe",
            Target::Epic => "the Epic Games Store, uploaded later by hand with the BuildPatch Tool",
        };
        let mut text = format!(
            "Automatic checks of a small Windows game before its export.\nTarget: {target}\n"
        );
        for (level, title) in [
            (
                Level::Blocker,
                "Blockers. The export stops until they are fixed",
            ),
            (Level::Warning, "Warnings. The game still works"),
            (Level::Passed, "Passed"),
        ] {
            text.push_str(&format!("\n{title}:\n"));
            let mut results = self.of(level).peekable();
            if results.peek().is_none() {
                text.push_str("- none\n");
            }
            for issue in results {
                text.push_str(&format!("- {issue}\n"));
            }
        }
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serious_results_come_first_and_long_lists_stay_short() {
        let report = Report::new(vec![
            Issue::Links,
            Issue::Unsigned,
            Issue::ProgramMissing,
            Issue::EmptyStart("Orman".into()),
        ]);
        assert!(report.blocked());
        assert_eq!(
            report.issues,
            [
                Issue::EmptyStart("Orman".into()),
                Issue::ProgramMissing,
                Issue::Unsigned,
                Issue::Links
            ]
        );
        let names: Vec<String> = (1..=7).map(|n| format!("Taş {n}")).collect();
        let text = Issue::AssetMissing("Taş.glb".into(), names).to_string();
        assert!(
            text.ends_with("Used by: Taş 1, Taş 2, Taş 3, Taş 4 and 3 more."),
            "{text}"
        );
        assert!(!Report::new(vec![Issue::Unsigned]).blocked());
        let one = Issue::StartScene("Orman".into(), 1).to_string();
        assert!(one.ends_with("with 1 visible object."), "{one}");
        assert_eq!(
            [700, 300 << 10, 250 << 20].map(size),
            ["1 KB", "0.3 MB", "250 MB"]
        );
    }

    #[test]
    fn an_outline_for_a_review_holds_the_results_and_nothing_else() {
        let settings = Settings {
            target: Target::Steam,
            folder: r"C:\Users\Elif\Oyunlar".into(),
            steam_app: "2468101".into(),
            steam_depot: "2468102".into(),
            ..Settings::default()
        };
        let report = Report::new(vec![
            Issue::Links,
            Issue::Unfinished(3, 4, vec!["Dördüncü altın".into()]),
            Issue::Secret("ayarlar.gltf".into(), Secret::Service),
        ]);
        let text = report.outline(&settings);
        let order = [
            "Steam",
            "Blockers",
            "“ayarlar.gltf” contains what looks like the key",
            "Warnings",
            "Dördüncü altın",
            "Passed",
            "Every object finds",
        ];
        let places: Vec<_> = order.iter().map(|part| text.find(part)).collect();
        assert!(
            places.iter().all(Option::is_some) && places.is_sorted(),
            "{text}"
        );
        for private in ["Elif", "2468101", "2468102"] {
            assert!(!text.contains(private), "{private}");
        }
        let empty = Report::default().outline(&Settings::default());
        assert_eq!(empty.matches("- none").count(), 3, "{empty}");
    }
}
