//! The export window without a display: choices, results, progress, result and consent.

use std::path::{Path, PathBuf};

use egui::{Event, Key, Modifiers, Pos2, Vec2, pos2, vec2};
use rengine_ai::provider::{self, Provider};
use rengine_export::{
    ExportError, Finished, Issue, Progress, Report, SelfTest, Settings, Step, Target,
    trial::{Outcome, Trial},
};

use super::Harness;
use crate::{
    export::{Advice, Command, Failure, View, Work, request},
    locale::with_display,
    panels::Dialog,
};

impl Harness {
    /// A saved project with the window open and these results of its checks.
    fn checked(turkish: bool, size: Option<Vec2>, issues: Vec<Issue>) -> Self {
        let mut app = Self {
            size,
            ..Self::default()
        };
        app.assistant.settings.user.turkish = turkish;
        app.home.export.stored = true;
        app.home.export.folder = "Oyunlar".into();
        app.open_export();
        assert_eq!(
            app.panels.take_export_command(),
            Some(Command::Check(false))
        );
        app.home.export.report = Some(Report { issues });
        app
    }
    /// Press the button in the bar at the top.
    fn open_export(&mut self) {
        self.frame(vec![]);
        self.click(self.export_place());
        assert!(matches!(self.panels.dialog, Some(Dialog::Export)));
    }
    /// Inside the button at the end of the free space, whether it has a text or not.
    fn export_place(&self) -> Pos2 {
        let width = self.size.unwrap_or(vec2(1024., 680.)).x;
        let end = if width < 790. { 142. } else { 273. };
        pos2(width - end - 17., 27.)
    }
    fn shows(&mut self, part: &str) -> bool {
        self.frame(vec![]);
        self.frame(vec![]);
        self.labels.iter().any(|(label, _)| label.contains(part))
    }
    fn press_key(&mut self, key: Key) {
        self.frame(vec![Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }]);
    }
    /// Replace the text of a field that is found by its hint or by its content.
    fn write(&mut self, field: &str, text: &str) {
        self.press_label(field);
        self.frame(vec![Event::Key {
            key: Key::A,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::COMMAND,
        }]);
        self.frame(vec![Event::Text(text.into())]);
    }
    /// No text leaves the sides of the window that begins with this title.
    fn assert_inside(&mut self, title: &str) {
        self.target(title);
        let size = self.size.unwrap_or(vec2(1024., 680.));
        let width = (size.x - 68.).clamp(230., 720.);
        let (left, right) = ((size.x - width) / 2_f32, (size.x + width) / 2_f32);
        let first = self.labels.iter().rposition(|(text, _)| text == title);
        for (text, r) in self.labels.iter().skip(first.unwrap_or_default()) {
            assert!(
                r.left() >= left - 1. && r.right() <= right + 1.,
                "{title}, {size:?}: {text} at {r:?}"
            );
        }
    }
}

fn game(path: &str) -> Finished {
    Finished {
        path: path.into(),
        bytes: 24 << 20,
        test: SelfTest {
            title: "Üç".into(),
            objects: 12,
            models: 1,
            textures: 2,
            sounds: 3,
            trial: Some(Trial {
                outcome: Outcome::Finished,
                score: 4,
                goal: 4,
                seconds: 38,
                missed: vec![],
            }),
            ..SelfTest::default()
        },
        report: Report {
            issues: vec![Issue::Unsigned, Issue::Links],
        },
    }
}

fn work(checking: bool, stopping: bool) -> Option<Work> {
    Some(Work {
        step: if checking { Step::Check } else { Step::Test },
        share: 0.48,
        checking,
        stopping,
    })
}

#[test]
fn problems_stop_the_export_and_warnings_do_not() {
    let missing = Issue::AssetMissing("Şövalye.glb".into(), vec!["Kule".into()]);
    let mut app = Harness::checked(
        false,
        None,
        vec![missing.clone(), Issue::Unsigned, Issue::Links],
    );
    assert!(app.shows("1 problem stops the export."));
    assert!(app.shows(&missing.to_string()));
    assert!(app.shows("1 warning"));
    assert!(!app.shows("The game can still be exported."));
    assert!(app.shows("1 check passed"));
    assert!(app.shows("Fix the problems above, then check again."));
    app.press_label("Export");
    assert_eq!(app.panels.take_export_command(), None);
    app.press_label("Check again");
    assert_eq!(
        app.panels.take_export_command(),
        Some(Command::Check(false))
    );

    app.home.export.report = Some(Report {
        issues: vec![Issue::Goalless, Issue::Unsigned, Issue::Links],
    });
    assert!(app.shows("2 warnings. The game can still be exported."));
    assert!(!app.shows("the export."));
    app.press_label("Export");
    let Some(Command::Start(settings)) = app.panels.take_export_command() else {
        unreachable!("a warning stopped the export")
    };
    assert_eq!(settings.target, Target::Friend);
    assert_eq!(settings.folder, PathBuf::from("Oyunlar"));
    assert!(!settings.turkish && !settings.instructions_turkish);
}

#[test]
fn turkish_authors_get_a_turkish_game_and_turkish_instructions() {
    let mut app = Harness::checked(true, None, vec![Issue::Unsigned, Issue::Links]);
    assert!(app.shows("1 uyarı. Oyun yine de dışa aktarılabilir."));
    assert!(app.shows("1 denetim tamam"));
    app.press_label("Dışa aktar");
    assert!(matches!(
        app.panels.take_export_command(),
        Some(Command::Start(settings)) if settings.turkish && settings.instructions_turkish
    ));
    // The language of the game is a choice of its own.
    app.press_label("English");
    app.press_label("Dışa aktar");
    assert!(matches!(
        app.panels.take_export_command(),
        Some(Command::Start(settings)) if !settings.turkish && settings.instructions_turkish
    ));
}

#[test]
fn only_a_saved_project_is_checked_and_exported() {
    let mut app = Harness::default();
    app.open_export();
    assert_eq!(app.panels.take_export_command(), None);
    assert!(app.shows("This scene has no project folder."));
    app.press_label("Export");
    assert_eq!(app.panels.take_export_command(), None);
    app.press_key(Key::Escape);
    assert!(app.panels.dialog.is_none());
    assert!(matches!(
        app.panels.take_export_command(),
        Some(Command::Close(_))
    ));

    app.home.export.stored = true;
    app.home.dirty = true;
    app.home.export.report = Some(Report {
        issues: vec![Issue::ProgramMissing],
    });
    app.open_export();
    assert_eq!(app.panels.take_export_command(), None);
    // Results of the older file would only confuse.
    assert!(!app.shows(&Issue::ProgramMissing.to_string()));
    assert!(app.shows("Save your changes first."));
    app.assistant.busy = true;
    app.press_label("Save and check");
    assert_eq!(app.panels.take_export_command(), None);
    app.assistant.busy = false;
    app.press_label("Save and check");
    assert_eq!(app.panels.take_export_command(), Some(Command::Check(true)));

    app.home.dirty = false;
    app.home.export.report = None;
    app.press_label("Check the project");
    assert_eq!(
        app.panels.take_export_command(),
        Some(Command::Check(false))
    );
    app.home.export.report = Some(Report { issues: vec![] });
    assert!(app.shows("Choose a folder for the finished game."));
    app.press_label("Export");
    assert_eq!(app.panels.take_export_command(), None);
}

#[test]
fn play_and_open_reviews_keep_the_window_closed() {
    let mut app = Harness::default();
    let place = app.export_place();
    app.playing = true;
    app.frame(vec![]);
    app.click(place);
    assert!(app.panels.dialog.is_none());
    app.playing = false;
    app.assistant.review = Some(crate::Review {
        title: "Preview".into(),
        detail: String::new(),
        preview: true,
        confirm: "Accept",
    });
    app.frame(vec![]);
    app.click(place);
    assert!(app.panels.dialog.is_none());
    app.assistant.review = None;
    app.frame(vec![]);
    app.click(place);
    assert!(matches!(app.panels.dialog, Some(Dialog::Export)));
}

#[test]
fn a_store_needs_valid_numbers_and_shows_mistakes_at_their_field() {
    let mut app = Harness::checked(false, None, vec![Issue::Unsigned, Issue::Links]);
    app.press_label("Steam");
    // The warning about files from another person does not fit a store.
    assert!(!app.shows(&Issue::Unsigned.to_string()));
    assert!(app.shows(&Issue::SteamApp.to_string()));
    assert!(app.shows("Fill in the marked fields first."));
    app.press_label("Export");
    assert_eq!(app.panels.take_export_command(), None);
    app.write("1234560", "480");
    app.write("1234561", "480x");
    assert!(!app.shows(&Issue::SteamApp.to_string()));
    assert!(app.shows(&Issue::SteamDepot.to_string()));
    app.write("480x", "480");
    assert!(app.shows(&Issue::SteamSameId.to_string()));
    app.write("1.0.0", "bir iki");
    assert!(app.shows(&Issue::Version.to_string()));
    app.write("bir iki", "1.2.0");
    app.press_label("Export");
    let Some(Command::Start(settings)) = app.panels.take_export_command() else {
        unreachable!("valid numbers did not start the export")
    };
    assert_eq!(settings.target, Target::Steam);
    assert_eq!(settings.version, "1.2.0");
    assert_eq!(settings.steam_app, "480");

    app.press_label("Epic Games Store");
    assert!(app.shows("Client ID") && !app.shows("App ID"));
    app.press_label("Export");
    assert!(matches!(
        app.panels.take_export_command(),
        Some(Command::Start(settings)) if settings.target == Target::Epic
    ));
}

#[test]
fn results_follow_the_choices_like_a_new_check() -> Result<(), Box<dyn std::error::Error>> {
    let check = |settings: &Settings| {
        let nowhere = Path::new("no such project");
        rengine_export::check(nowhere, nowhere, settings, &Progress::default())
            .map_err(|_| "cancelled")
    };
    let mut view = View {
        report: Some(check(&Settings::default())?),
        ..View::default()
    };
    let steam = Settings {
        target: Target::Steam,
        steam_app: "480".into(),
        ..Settings::default()
    };
    let mut epic = Settings {
        target: Target::Epic,
        version: "bir iki".into(),
        ..Settings::default()
    };
    epic.epic.product = "boş luk".into();
    for settings in [Settings::default(), steam.clone(), epic] {
        let results = view.results(&settings).ok_or("no results")?;
        assert_eq!(results, check(&settings)?);
        assert!(results.blocked());
    }
    // The export checks again. Its problems replace the older results.
    view.report = Some(Report {
        issues: vec![Issue::Unsigned, Issue::Links],
    });
    let later = Report {
        issues: vec![Issue::ProgramMissing, Issue::Store],
    };
    view.outcome = Some(Err(Failure::Export(ExportError::Blocked(later))));
    let friend = view.results(&Settings::default()).ok_or("no results")?;
    assert_eq!(friend.issues, [Issue::ProgramMissing, Issue::Unsigned]);
    let steam = view.results(&steam).ok_or("no results")?;
    assert_eq!(steam.issues, [Issue::ProgramMissing, Issue::SteamDepot]);
    view.outcome = None;
    view.report = None;
    assert!(view.results(&Settings::default()).is_none());
    Ok(())
}

#[test]
fn a_running_export_ends_only_by_escape_or_its_button() {
    let mut app = Harness::checked(false, None, vec![Issue::Links]);
    app.home.export.work = work(false, false);
    assert!(app.shows("Exporting the game") && app.shows("48%"));
    assert!(app.shows("Pack the ZIP file") && !app.shows("Checks"));
    app.click(pos2(5., 400.));
    app.frame(vec![]);
    assert_eq!(app.panels.take_export_command(), None);
    assert!(matches!(app.panels.dialog, Some(Dialog::Export)));
    app.press_key(Key::Escape);
    assert_eq!(app.panels.take_export_command(), Some(Command::Cancel));
    assert!(matches!(app.panels.dialog, Some(Dialog::Export)));
    app.press_label("Cancel the export");
    assert_eq!(app.panels.take_export_command(), Some(Command::Cancel));
    app.home.export.work = work(false, true);
    app.press_label("Stopping…");
    assert_eq!(app.panels.take_export_command(), None);

    app.home.export.work = None;
    app.home.export.outcome = Some(Err(Failure::Export(ExportError::Cancelled)));
    assert!(app.shows("Nothing was left behind."));
    app.press_label("Export");
    assert!(matches!(
        app.panels.take_export_command(),
        Some(Command::Start(_))
    ));
}

#[test]
fn checks_show_their_progress_and_can_be_cancelled() {
    let mut app = Harness::checked(true, None, vec![]);
    app.home.export.report = None;
    app.home.export.work = work(true, false);
    assert!(app.shows("%48") && app.shows("Denetimler henüz bitmedi."));
    app.press_label("Denetimleri iptal et");
    assert_eq!(app.panels.take_export_command(), Some(Command::Cancel));
    // The choices stay usable, and leaving ends the checks.
    app.press_label("Steam");
    app.press_key(Key::Escape);
    assert!(app.panels.dialog.is_none());
    assert!(matches!(
        app.panels.take_export_command(),
        Some(Command::Close(settings)) if settings.target == Target::Steam
    ));
}

#[test]
fn the_finished_game_shows_its_folder_its_test_and_the_next_step() {
    let mut app = Harness::checked(false, None, vec![Issue::Links]);
    app.home.export.outcome = Some(Ok(game("C:/Oyunlar/Üç.zip")));
    assert!(app.shows("The game is ready"));
    assert!(app.shows("Üç.zip · 24.0 MB") && app.shows("C:/Oyunlar/Üç.zip"));
    assert!(app.shows(&Issue::Finished(4, 4, 38).to_string()));
    assert!(app.shows("Objects: 12 · models: 1 · textures: 2 · sounds: 3"));
    assert!(app.shows("Send this ZIP file to your friend."));
    assert!(app.shows(&Issue::Unsigned.to_string()));
    app.press_label("Show in folder");
    assert_eq!(app.panels.take_export_command(), Some(Command::Reveal));
    app.press_label("Back to the choices");
    assert_eq!(app.panels.take_export_command(), Some(Command::Again));
    // Closing and opening again shows the same page as long as the runtime keeps the result.
    app.press_key(Key::Escape);
    assert!(app.panels.dialog.is_none());
    app.panels.take_export_command();
    app.open_export();
    assert_eq!(app.panels.take_export_command(), None);

    app.home.export.outcome = None;
    app.press_label("Steam");
    app.home.export.outcome = Some(Ok(game("C:/Oyunlar/Uc-Steam")));
    assert!(app.shows("Nothing was uploaded.") && app.shows("SteamPipe"));
}

#[test]
fn every_failure_is_readable_above_the_main_button() {
    let reason = "“Kule.glb” is missing or damaged. Extract the ZIP file again.";
    let failures = || {
        [
            Failure::Editor("Save the project first. The export uses the saved files."),
            Failure::Export(ExportError::Folder),
            Failure::Export(ExportError::Write(std::io::Error::other("C:/secret"))),
            Failure::Export(ExportError::Silent),
            Failure::Export(ExportError::Test(reason.into())),
            Failure::Export(ExportError::Verify),
        ]
    };
    for turkish in [false, true] {
        for size in [vec2(1024., 680.), vec2(900., 540.), vec2(600., 360.)] {
            let mut app = Harness::checked(turkish, Some(size), vec![Issue::Links]);
            for failure in failures() {
                let text = with_display(turkish, false, || crate::locale::failure(&failure));
                app.home.export.outcome = Some(Err(failure));
                app.target(&text);
                assert!(!app.shows("secret"));
                app.target(if turkish { "Dışa aktar" } else { "Export" });
                app.assert_inside(if turkish {
                    "Oyunu dışa aktar"
                } else {
                    "Export the game"
                });
            }
        }
    }
}

#[test]
fn nothing_is_sent_to_an_ai_before_its_text_was_read() {
    let mut app = Harness::checked(
        false,
        Some(vec2(1024., 1000.)),
        vec![Issue::EmptyStart("Orman".into()), Issue::Links],
    );
    assert!(app.shows("The export works without it."));
    app.press_label("Read the text for the AI…");
    assert_eq!(app.panels.take_export_command(), None);
    assert!(!app.shows("Receiver:"));

    app.assistant.active = Some((Provider::OpenAi, "gpt-model".into()));
    app.press_label("Read the text for the AI…");
    let receiver = format!("{} / gpt-model", Provider::OpenAi.label());
    assert_eq!(app.panels.take_export_command(), None);
    assert!(app.shows(&format!("Receiver: {receiver}")));
    app.press_label("Do not send");
    assert_eq!(app.panels.take_export_command(), None);
    app.press_label("Read the text for the AI…");
    // Escape only leaves the question.
    app.press_key(Key::Escape);
    assert_eq!(app.panels.take_export_command(), None);
    assert!(matches!(app.panels.dialog, Some(Dialog::Export)));
    app.press_label("Read the text for the AI…");
    app.frame(vec![]);
    app.frame(vec![]);
    let shown: Vec<_> = app.labels.iter().map(|(text, _)| text.clone()).collect();
    app.press_label("Send once");
    let Some(Command::Advise(consent)) = app.panels.take_export_command() else {
        unreachable!("the consent was not sent")
    };
    assert_eq!(consent.receiver, receiver);
    assert!(shown.contains(&consent.text.trim().to_owned()));
    assert!(consent.text.contains("Orman") && consent.text.contains("answer in English"));
    assert!(!consent.text.contains("Oyunlar"));

    app.home.export.advice = Advice::Waiting(receiver.clone());
    app.press_label("Stop waiting");
    assert_eq!(app.panels.take_export_command(), Some(Command::Dismiss));
    app.home.export.advice = Advice::Answer(receiver, "Add an object first.".into());
    assert!(app.shows("Add an object first.") && app.shows("Nothing was changed."));
    app.press_label("Remove the answer");
    assert_eq!(app.panels.take_export_command(), Some(Command::Dismiss));
    // A failed review can be sent again after its text was read again.
    app.home.export.advice = Advice::Failed(provider::Error::Limit.to_string());
    assert!(app.shows("Wait before retrying."));
    app.press_label("Read the text for the AI…");
    app.target("Send once");
}

#[test]
fn a_failed_review_gives_its_reason_in_turkish() {
    use provider::Error;
    for error in [
        Error::Settings,
        Error::CodexUnavailable,
        Error::SignIn,
        Error::Disconnected,
        Error::Vault,
        Error::Access,
        Error::Model,
        Error::Quota,
        Error::Billing,
        Error::Limit,
        Error::Request,
        Error::ContextFull,
        Error::Prompt,
        Error::Proposal,
    ] {
        let english = error.to_string();
        let turkish = crate::localize(&english, true).into_owned();
        assert_ne!(turkish, english);
        let mut app = Harness::checked(true, None, vec![Issue::Links]);
        app.home.export.advice = Advice::Failed(english);
        assert!(app.shows(&turkish), "{turkish}");
    }
}

#[test]
fn a_long_review_is_cut_at_a_whole_result_and_holds_no_folder_or_number() {
    let settings = Settings {
        target: Target::Steam,
        folder: "C:/Users/Elif/Oyunlar".into(),
        steam_app: "123987".into(),
        steam_depot: "123988".into(),
        ..Settings::default()
    };
    let text = |issues| request(&Report { issues }, &settings, true);
    let short = text(vec![Issue::EmptyStart("Orman".into())]);
    assert!(short.contains("answer in Turkish") && short.contains("“Orman”"));
    assert!(short.ends_with("- none\n"), "{short}");
    let name = |n| format!("{}{n}.glb", "Uzun Ad ".repeat(12));
    let long = text((0..60).map(|n| Issue::LocalPath(name(n))).collect());
    assert!((3800..=4096).contains(&long.chars().count()));
    assert!(long.ends_with("length limit.\n"), "{long}");
    let results: Vec<_> = long.lines().filter(|line| line.contains(".glb")).collect();
    assert!(results.len() > 10 && results.iter().all(|line| line.ends_with('.')));
    for private in ["Elif", "123987", "123988"] {
        assert!(!short.contains(private) && !long.contains(private));
    }
}

#[test]
fn stored_choices_return_and_a_copied_path_loses_its_quotes() {
    let mut app = Harness::default();
    app.home.export.stored = true;
    let kept = Settings {
        target: Target::Steam,
        folder: "D:/Kayıt".into(),
        turkish: true,
        ..Settings::default()
    };
    app.panels.restore_export(kept.clone());
    app.open_export();
    assert!(app.shows("D:/Kayıt"));
    app.write("D:/Kayıt", "\"D:/Yeni Klasör\"");
    app.press_key(Key::Escape);
    let wanted = Settings {
        folder: "D:/Yeni Klasör".into(),
        ..kept
    };
    assert_eq!(
        app.panels.take_export_command(),
        Some(Command::Close(wanted.clone()))
    );
    app.open_export();
    app.panels.take_export_command();
    if cfg!(windows) {
        app.press_label("Choose folder…");
        assert_eq!(
            app.panels.take_export_command(),
            Some(Command::Browse("D:/Yeni Klasör".into()))
        );
        app.home.export.browsing = true;
        app.press_label("Choose folder…");
        assert_eq!(app.panels.take_export_command(), None);
        app.home.export.browsing = false;
    }
    app.panels.export_to("E:/Oyun".into());
    assert!(app.shows("E:/Oyun"));
    // The next project starts with its own choices.
    app.panels.switch_workspace(Default::default());
    app.home.export.folder = "F:/Başka".into();
    app.open_export();
    assert!(app.shows("F:/Başka") && !app.shows("E:/Oyun"));
}

#[test]
fn every_page_fits_in_both_languages_down_to_a_small_window() {
    let issues = vec![
        Issue::AssetMissing("Şövalye.glb".into(), vec!["Kule".into(), "Kapı".into()]),
        Issue::ProgramMissing,
        Issue::OtherScenes(vec!["Orman".into(), "Mağara".into()]),
        Issue::Unsigned,
        Issue::Links,
        Issue::NoSecrets,
    ];
    for (size, turkish) in [
        vec2(600., 360.),
        vec2(900., 540.),
        vec2(1024., 680.),
        vec2(1920., 1080.),
    ]
    .into_iter()
    .flat_map(|size| [(size, false), (size, true)])
    {
        let mut app = Harness::checked(turkish, Some(size), issues.clone());
        app.assistant.settings.user.high_contrast = size.x == 900.;
        app.assistant.active = Some((Provider::OpenAi, "gpt-model".into()));
        let word = |english: &'static str, local: &'static str| {
            if turkish { local } else { english }
        };
        for target in [Target::Friend, Target::Steam, Target::Epic] {
            let settings = Settings {
                target,
                folder: "D:/Çok uzun bir klasör adı/Projeler/Biten oyunlar/Yılbaşı".into(),
                ..Settings::default()
            };
            app.panels.restore_export(settings);
            app.target(word("Export", "Dışa aktar"));
            app.assert_inside(word("Export the game", "Oyunu dışa aktar"));
        }
        app.panels.restore_export(Settings::default());
        app.home.export.work = work(false, false);
        app.target(word("Cancel the export", "Dışa aktarmayı iptal et"));
        app.assert_inside(word("Exporting the game", "Oyun dışa aktarılıyor"));
        app.home.export.work = None;
        app.home.export.outcome = Some(Ok(game("D:/Çok uzun bir klasör adı/Üç.zip")));
        app.target(word("Show in folder", "Klasörde göster"));
        app.target(word("Back to the choices", "Seçimlere dön"));
        app.assert_inside(word("The game is ready", "Oyun hazır"));
        app.home.export.outcome = None;
    }
}

#[test]
fn the_header_keeps_its_space_in_both_languages() {
    for (width, turkish) in [900., 1024., 1152., 1360., 1920.]
        .into_iter()
        .flat_map(|width| [(width, false), (width, true)])
    {
        let mut app = Harness {
            size: Some(vec2(width, 680.)),
            ..Harness::default()
        };
        app.assistant.settings.user.turkish = turkish;
        app.frame(vec![]);
        app.frame(vec![]);
        let row: Vec<_> = app
            .labels
            .iter()
            .filter(|(text, r)| r.bottom() < 54. && !text.is_empty())
            .cloned()
            .collect();
        for (n, (text, r)) in row.iter().enumerate() {
            for (other, place) in &row[n + 1..] {
                assert!(!r.intersects(*place), "{text} and {other} at {width}");
            }
        }
        if width >= 1024. {
            let name = if turkish { "Dışa aktar" } else { "Export" };
            assert!(row.iter().any(|(text, _)| text == name), "{row:?}");
        }
    }
}
