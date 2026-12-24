//! Upload scripts for SteamPipe. Nothing here talks to Steam.
//!
//! Layout and keys: <https://partner.steamgames.com/doc/sdk/uploading>

use crate::{Issue, Settings};

/// App ID and Depot ID, if both are valid.
fn numbers(settings: &Settings) -> (Option<u32>, Option<u32>) {
    let number = |text: &str| text.trim().parse::<u32>().ok().filter(|n| *n > 0);
    (number(&settings.steam_app), number(&settings.steam_depot))
}

pub(crate) fn check(settings: &Settings, issues: &mut Vec<Issue>) {
    let before = issues.len();
    let (app, depot) = numbers(settings);
    if app.is_none() {
        issues.push(Issue::SteamApp);
    }
    if depot.is_none() {
        issues.push(Issue::SteamDepot);
    }
    if app.is_some() && app == depot {
        issues.push(Issue::SteamSameId);
    }
    if !version(&settings.version) {
        issues.push(Issue::Version);
    }
    if issues.len() == before {
        issues.push(Issue::Store);
    }
}

/// Text that both stores accept as the name of a build.
pub(crate) fn version(text: &str) -> bool {
    (1..=100).contains(&text.len())
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".+-_".contains(&b))
}

/// Names and content of the scripts: the upload, a rehearsal without an upload, and the depot.
pub(crate) fn scripts(name: &str, settings: &Settings) -> Option<[(String, String); 3]> {
    let (Some(app), Some(depot)) = numbers(settings) else {
        return None;
    };
    let build = |rehearsal: bool| {
        let preview = if rehearsal {
            "\t\"Preview\" \"1\"\n"
        } else {
            ""
        };
        // SetLive is left out on purpose: people decide on the Builds page who gets a build.
        format!(
            "\"AppBuild\"\n{{\n\
             \t\"AppID\" \"{app}\"\n\
             \t\"Desc\" \"{name} {version}\"\n\
             {preview}\
             \t\"ContentRoot\" \"..\\content\"\n\
             \t\"BuildOutput\" \"..\\output\"\n\
             \t\"Depots\"\n\t{{\n\
             \t\t\"{depot}\" \"depot_build_{depot}.vdf\"\n\
             \t}}\n}}\n",
            version = settings.version,
        )
    };
    let files = format!(
        "\"DepotBuild\"\n{{\n\
         \t\"DepotID\" \"{depot}\"\n\
         \t\"FileMapping\"\n\t{{\n\
         \t\t\"LocalPath\" \"*\"\n\
         \t\t\"DepotPath\" \".\"\n\
         \t\t\"Recursive\" \"1\"\n\
         \t}}\n}}\n"
    );
    Some([
        (format!("app_build_{app}.vdf"), build(false)),
        (format!("app_build_{app}_preview.vdf"), build(true)),
        (format!("depot_build_{depot}.vdf"), files),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(app: &str, depot: &str) -> Settings {
        Settings {
            steam_app: app.into(),
            steam_depot: depot.into(),
            ..Settings::default()
        }
    }

    fn found(settings: &Settings) -> Vec<Issue> {
        let mut issues = vec![];
        check(settings, &mut issues);
        issues
    }

    #[test]
    fn only_real_numbers_are_accepted() {
        assert_eq!(found(&settings("480", "481")), [Issue::Store]);
        assert_eq!(found(&settings(" 480 ", "481")), [Issue::Store]);
        for text in ["", "0", "-5", "48O", "4294967296", "1 2", "0x1e0"] {
            assert_eq!(found(&settings(text, "481")), [Issue::SteamApp], "{text}");
            assert_eq!(found(&settings("480", text)), [Issue::SteamDepot], "{text}");
            assert!(scripts("Oyun", &settings(text, "481")).is_none());
        }
        assert_eq!(found(&settings("480", "480")), [Issue::SteamSameId]);
        let mut spaces = settings("480", "481");
        for text in ["", "1 0", "1.0\"", "ğ", &"1".repeat(101)] {
            spaces.version = text.into();
            assert_eq!(found(&spaces), [Issue::Version], "{text}");
        }
    }

    #[test]
    fn scripts_name_one_depot_and_never_a_branch() -> Result<(), &'static str> {
        let [app, preview, depot] =
            scripts("Kristal-Avi", &settings("480", "481")).ok_or("no scripts")?;
        assert_eq!(app.0, "app_build_480.vdf");
        assert_eq!(preview.0, "app_build_480_preview.vdf");
        assert_eq!(depot.0, "depot_build_481.vdf");
        assert_eq!(
            app.1,
            "\"AppBuild\"\n{\n\t\"AppID\" \"480\"\n\t\"Desc\" \"Kristal-Avi 1.0.0\"\n\
             \t\"ContentRoot\" \"..\\content\"\n\t\"BuildOutput\" \"..\\output\"\n\
             \t\"Depots\"\n\t{\n\t\t\"481\" \"depot_build_481.vdf\"\n\t}\n}\n"
        );
        assert_eq!(preview.1.replace("\t\"Preview\" \"1\"\n", ""), app.1);
        assert!(preview.1.contains("\"Preview\" \"1\""));
        for text in [&app.1, &preview.1, &depot.1] {
            assert!(text.is_ascii() && !text.contains("SetLive"));
            assert_eq!(text.matches('{').count(), text.matches('}').count());
        }
        Ok(())
    }
}
