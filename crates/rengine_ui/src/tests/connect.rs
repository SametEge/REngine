//! The dialog for external AI programs and the places that lead to it.
use super::*;
use crate::connect::{Event, *};
use crate::panels::Dialog;
use std::sync::{Arc, Mutex};

const AGENT: Agent = Agent::ClaudeCode;

fn program(found: Found, setup: Setup) -> Program {
    Program {
        found,
        setup,
        allowed: (setup != Setup::None).then(Permissions::reviewed),
        files: if setup == Setup::None {
            Vec::new()
        } else {
            vec![".mcp.json".into(), ".claude/skills/rengine/SKILL.md".into()]
        },
        manual: Some(Manual {
            file: ".mcp.json".into(),
            text: "{\n  \"mcpServers\": {\n    \"rengine\": {}\n  }\n}\n".into(),
        }),
        ..Default::default()
    }
}

/// An open project with the dialog in front of it.
fn opened(state: Program) -> Harness {
    let mut app = Harness {
        size: Some(vec2(1200., 1500.)),
        ..Default::default()
    };
    app.home.connect.folder = Some("D:/Oyunlar/Orman".into());
    for agent in Agent::ALL {
        let other = program(Found::No, Setup::None);
        app.home.connect.programs.insert(agent, other);
    }
    app.home.connect.programs.insert(AGENT, state);
    app.panels.dialog = Some(Dialog::Connect);
    settle(&mut app);
    app
}

fn settle(app: &mut Harness) {
    for _ in 0..15 {
        app.frame(vec![]);
    }
}

fn has(app: &Harness, text: &str) -> bool {
    app.labels.iter().any(|(label, _)| label == text)
}

fn proposal() -> Proposal {
    Proposal {
        agent: AGENT,
        title: "Two trees next to the tent".into(),
        changes: 2,
    }
}

fn staged() -> crate::Review {
    crate::Review {
        title: "2 proposed changes".into(),
        detail: "Add Tree\nAdd Tree 2".into(),
        confirm: "Apply",
        preview: true,
    }
}

#[test]
fn nothing_is_open_before_the_person_asks_for_it() {
    let view = View::default();
    assert_eq!(view.access, Access::Off);
    assert_eq!(view.live().count(), 0);
    for agent in Agent::ALL {
        assert_eq!(view.program(agent), &Program::default());
        assert_eq!(view.program(agent).allowed, None);
    }
    let mut app = Harness::default();
    app.home.connect.folder = Some("D:/Oyunlar/Orman".into());
    settle(&mut app);
    assert!(app.panels.dialog.is_none());
    assert!(app.panels.take_connect_command().is_none());
    for agent in Agent::ALL {
        assert!(!has(&app, agent.label()));
    }
}

#[test]
fn opening_the_dialog_only_looks_for_the_programs() {
    let mut app = Harness::default();
    app.home.connect.folder = Some("D:/Oyunlar/Orman".into());
    app.press_label("Skills");
    app.press_label("AI programs · Setup");
    assert!(matches!(app.panels.dialog, Some(Dialog::Connect)));
    assert_eq!(app.panels.take_connect_command(), Some(Command::Search));
    settle(&mut app);
    app.target("AI programs");
    assert_eq!(app.panels.take_connect_command(), None);
    assert!(app.panels.take_request().is_none());
    assert!(app.panels.take_project_command().is_none());
}

#[test]
fn the_switch_reports_the_wanted_state_and_explains_the_present_one() {
    for (access, text, wanted) in [
        (Access::Off, "Off. No program can reach this editor.", true),
        (Access::Opening, "Opening the local connection…", false),
        (
            Access::Ready,
            "On. Only programs on this computer that you allowed can connect.",
            false,
        ),
        (
            Access::Failed,
            "The local connection could not be opened. Switch it off and on again.",
            false,
        ),
    ] {
        let mut app = opened(program(Found::Yes, Setup::None));
        app.home.connect.access = access;
        app.target(text);
        assert_eq!(app.panels.take_connect_command(), None);
        app.press_label("Access for AI programs");
        assert_eq!(
            app.panels.take_connect_command(),
            Some(Command::Enable(wanted))
        );
    }
    let mut app = opened(program(Found::Yes, Setup::None));
    let reason = "The server program of REngine is missing. Install REngine again.";
    app.home.connect.trouble = Some(reason.into());
    app.target(reason);
    app.target("Off. No program can reach this editor.");
    // The reason replaces the general text.
    app.home.connect.access = Access::Failed;
    app.target(reason);
    assert!(
        !app.labels
            .iter()
            .any(|(label, _)| label.contains("could not be opened"))
    );
    app.assistant.settings.user.turkish = true;
    app.target("REngine’in sunucu programı eksik. REngine’i yeniden kurun.");
}

#[test]
fn every_state_offers_the_step_that_comes_next() {
    let kept_out = Program {
        allowed: None,
        ..program(Found::Yes, Setup::Done)
    };
    for (state, text, action, command) in [
        (
            program(Found::Yes, Setup::None),
            "Found · Not connected",
            "Connect",
            Command::Install(AGENT),
        ),
        (
            program(Found::No, Setup::None),
            "Not found",
            "Connect anyway",
            Command::Install(AGENT),
        ),
        (
            program(Found::No, Setup::None),
            "Not found",
            "Search again",
            Command::Search,
        ),
        (
            program(Found::Yes, Setup::Stale),
            "Needs a repair",
            "Repair",
            Command::Install(AGENT),
        ),
        (
            kept_out,
            "Set up · Not allowed",
            "Allow",
            Command::Allow(AGENT, Permissions::reviewed()),
        ),
        (
            program(Found::Yes, Setup::Done),
            "Set up · Not connected",
            "Open the folder",
            Command::Folder,
        ),
    ] {
        let mut app = opened(state.clone());
        app.target(text);
        app.press_label(action);
        assert_eq!(app.panels.take_connect_command(), Some(command), "{action}");
        assert_eq!(app.panels.take_connect_command(), None);
        assert!(app.panels.take_request().is_none());
        // A second click has to wait for a setup that is still being written.
        if matches!(command, Command::Install(_)) {
            let busy = Program {
                busy: true,
                ..state
            };
            app.home.connect.programs.insert(AGENT, busy);
            app.target("Working…");
            app.press_label(action);
            assert_eq!(app.panels.take_connect_command(), None);
        }
    }
}

#[test]
fn only_a_program_that_may_connect_is_said_to_open_the_editor() {
    let line = "If REngine is closed, the program opens it with this project.";
    let mut app = opened(program(Found::Yes, Setup::Done));
    assert!(!has(&app, line), "the access is off");
    app.home.connect.access = Access::Ready;
    app.target(line);
    let kept_out = Program {
        allowed: None,
        ..program(Found::Yes, Setup::Done)
    };
    app.home.connect.programs.insert(AGENT, kept_out);
    settle(&mut app);
    assert!(!has(&app, line), "the program is kept out");
}

#[test]
fn a_removal_needs_a_second_click() {
    let mut app = opened(program(Found::Yes, Setup::Done));
    app.press_label("Remove…");
    app.press_label("Cancel");
    app.target("Remove…");
    assert_eq!(app.panels.take_connect_command(), None);
    app.press_label("Remove…");
    // Another program must not inherit the open question.
    app.press_label("Codex");
    app.press_label("Claude Code");
    app.press_label("Remove…");
    assert_eq!(app.panels.take_connect_command(), None);
    app.press_label("Remove");
    assert_eq!(
        app.panels.take_connect_command(),
        Some(Command::Remove(AGENT))
    );
    app.target("Remove…");
}

#[test]
fn permissions_change_one_value_and_nothing_while_a_program_is_kept_out() {
    let all = Permissions::reviewed();
    for (label, command) in [
        (
            "Suggest changes",
            Command::Allow(AGENT, Permissions { edit: false, ..all }),
        ),
        (
            "Start and test the game",
            Command::Allow(AGENT, Permissions { play: false, ..all }),
        ),
        (
            "Check the export",
            Command::Allow(
                AGENT,
                Permissions {
                    export: false,
                    ..all
                },
            ),
        ),
        ("May work in this project", Command::Refuse(AGENT)),
    ] {
        let mut app = opened(program(Found::Yes, Setup::Done));
        app.press_label(label);
        assert_eq!(app.panels.take_connect_command(), Some(command));
        app.home.connect.programs.insert(
            AGENT,
            Program {
                allowed: None,
                ..program(Found::Yes, Setup::Done)
            },
        );
        app.press_label(label);
        let expected = matches!(command, Command::Refuse(_)).then_some(Command::Allow(AGENT, all));
        assert_eq!(app.panels.take_connect_command(), expected, "{label}");
    }
}

#[test]
fn copy_buttons_put_exactly_the_shown_text_on_the_clipboard() {
    let mut app = opened(program(Found::Yes, Setup::Done));
    let clipboard = Arc::new(Mutex::new(Vec::new()));
    let sink = clipboard.clone();
    app.ctx.on_end_pass(
        "clipboard",
        Arc::new(move |ctx: &Context| {
            ctx.output(|output| {
                for command in &output.commands {
                    if let egui::OutputCommand::CopyText(text) = command
                        && let Ok(mut texts) = sink.lock()
                    {
                        texts.push(text.clone());
                    }
                }
            });
        }),
    );
    app.press_label("Copy command");
    app.target("Copied");
    app.press_label("Copy request");
    app.press_label("Files and setup by hand");
    settle(&mut app);
    app.press_label("Copy entry");
    let texts = clipboard.lock().map(|t| t.clone()).unwrap_or_default();
    let manual = program(Found::Yes, Setup::Done).manual.unwrap_or_default();
    assert_eq!(texts.len(), 3, "{texts:?}");
    assert_eq!(texts[0], "pushd \"D:/Oyunlar/Orman\"\nclaude");
    assert!(texts[1].starts_with("Look at the scene that is open in REngine."));
    assert_eq!(texts[2], manual.text);
    // Antigravity has no start command, the folder is there instead.
    app.home
        .connect
        .programs
        .insert(Agent::Antigravity, program(Found::Yes, Setup::Done));
    app.press_label("Antigravity");
    app.press_label("Copy path");
    let last = clipboard.lock().map(|t| t.last().cloned());
    assert!(matches!(last, Ok(Some(text)) if text == "D:/Oyunlar/Orman"));
    assert_eq!(app.panels.take_connect_command(), None);
}

#[test]
fn a_connected_program_shows_its_age_and_its_requests() {
    let time = rengine_ai::provider::profiles::now();
    let mut app = opened(Program {
        live: true,
        used: time - 130,
        ..program(Found::Yes, Setup::Done)
    });
    let event = |what, count, refused| Event {
        agent: AGENT,
        what,
        count,
        refused,
        at: time - 3 * 3600,
    };
    app.home.connect.recent = vec![
        event(What::Proposed, 3, false),
        event(What::Applied, 1, false),
        event(What::Applied, 2, true),
        event(What::Played, 0, true),
        event(What::Proposed, 0, true),
        event(What::Undone, 0, true),
        Event {
            agent: Agent::Codex,
            ..event(What::Looked, 0, false)
        },
    ];
    app.target("Connected · Last request 2 min ago");
    for text in [
        "Prepared 3 changes",
        "You applied one change",
        "Could not apply 2 changes",
        "Wanted to start Play · Refused",
        "Wanted to change the scene · Refused",
        "Wanted to take back its last change · Refused",
        "3 h ago",
    ] {
        app.target(text);
    }
    // Requests of other programs belong to their own page, and the first steps are done.
    assert!(!has(&app, "Read the scene"));
    assert!(!has(&app, "Start Claude Code in the project folder."));
    app.target("Copy request");
    app.assistant.settings.user.turkish = true;
    for text in [
        "Bağlı · Son istek 2 dk önce",
        "3 değişiklik hazırladı",
        "Bir değişikliği uyguladınız",
        "2 değişiklik uygulanamadı",
        "Oyunu başlatmak istedi · Reddedildi",
        "Sahnede değişiklik yapmak istedi · Reddedildi",
        "Son değişikliğini geri almak istedi · Reddedildi",
        "3 sa önce",
    ] {
        app.target(text);
    }
}

#[test]
fn a_failed_setup_says_why_and_can_be_repeated() {
    use rengine_mcp::setup::SetupError;
    let mut app = opened(Program {
        problem: Some(SetupError::Damaged(".mcp.json".into()).to_string()),
        ..program(Found::Yes, Setup::None)
    });
    app.target("Has a problem");
    app.target(
        ".mcp.json is damaged. REngine did not change it. Repair or delete the file and try again.",
    );
    app.press_label("Connect");
    assert_eq!(
        app.panels.take_connect_command(),
        Some(Command::Install(AGENT))
    );
    app.assistant.settings.user.turkish = true;
    app.target("Sorun var");
    app.target(".mcp.json bozuk. REngine dosyaya dokunmadı. Dosyayı onarın veya silin, sonra yeniden deneyin.");
    // No sentence of the setup may reach a Turkish person in English.
    let file = || ".codex/config.toml".to_owned();
    for error in [
        SetupError::Damaged(file()),
        SetupError::Taken(file()),
        SetupError::Link(file()),
        SetupError::Changed(file()),
        SetupError::Files(file()),
        SetupError::Copy,
        SetupError::Program,
    ] {
        let named = error.to_string().contains(&file());
        let text = crate::localize(&error.to_string(), true).into_owned();
        assert_ne!(text, error.to_string());
        assert_eq!(text.contains(&file()), named, "{text}");
    }
}

/// Texts of the open dialog in drawing order, without the editor behind it.
fn dialog(app: &Harness) -> Vec<(String, Rect)> {
    app.labels
        .iter()
        .skip_while(|(label, _)| label != "AI programs" && label != "YZ programları")
        .cloned()
        .collect()
}

/// Every text of the dialog exists in both languages and stays inside the window, also with
/// the smallest window at 150 % zoom.
#[test]
fn the_dialog_is_complete_in_both_languages_and_fits() {
    let sizes = [
        vec2(360., 640.),
        vec2(600., 360.),
        vec2(900., 540.),
        vec2(1360., 800.),
        vec2(1200., 1500.),
    ];
    let programs = Agent::ALL.map(|agent| (agent, vec2(1200., 1500.)));
    let cases = sizes.map(|size| (AGENT, size)).into_iter().chain(programs);
    for ((agent, size), setup) in
        cases.flat_map(|case| [Setup::None, Setup::Stale, Setup::Done].map(|setup| (case, setup)))
    {
        let texts = [false, true].map(|turkish| {
            let mut app = Harness {
                size: Some(size),
                ..Default::default()
            };
            app.assistant.settings.user.turkish = turkish;
            app.home.connect.folder = Some("D:/Oyunlar/Çok uzun bir proje adı".into());
            app.home.connect.access = Access::Ready;
            app.home.connect.trouble =
                Some("Could not save the permissions for AI programs. They apply until you close REngine. Check free space and file permissions.".into());
            let state = program(Found::Yes, setup);
            app.home.connect.programs.insert(agent, state);
            app.panels.dialog = Some(Dialog::Connect);
            settle(&mut app);
            let screen = Rect::from_min_size(Pos2::ZERO, size);
            let window = app.ctx.memory(|m| m.area_rect(egui::Id::new("project_dialog")));
            assert!(
                window.is_some_and(|window| screen.contains_rect(window)),
                "{window:?} in {size:?}"
            );
            let texts = dialog(&app);
            assert!(texts.len() > 8, "{texts:?}");
            for (label, r) in &texts {
                assert!(
                    window.is_some_and(|w| r.left() >= w.left() && r.right() <= w.right()),
                    "{label} at {r:?} outside {window:?}"
                );
            }
            texts
        });
        let [english, turkish] = texts;
        for (label, _) in turkish {
            // Names of programs, folders and commands are the same everywhere.
            let name = !label.contains(' ') || label.contains("D:/") || label == AGENT.label();
            assert!(
                name || !english.iter().any(|(other, _)| *other == label),
                "{label} is not translated"
            );
        }
    }
}

#[test]
fn a_review_names_the_program_and_still_needs_the_click() {
    for dialog in [false, true] {
        for (action, accepted) in [("Apply", true), ("Discard", false)] {
            let mut app = Harness::default();
            app.home.connect.folder = Some("D:/Oyunlar/Orman".into());
            app.home.connect.proposal = Some(proposal());
            app.assistant.review = Some(staged());
            settle(&mut app);
            assert!(app.panels.dialog.is_none());
            app.target("Claude Code");
            app.target("2 proposed changes · “Two trees next to the tent”");
            if dialog {
                app.press_label("View diff");
                settle(&mut app);
                app.target("“Two trees next to the tent”");
                app.target("2 proposed changes");
            }
            assert!(app.panels.take_request().is_none());
            app.press_label(action);
            match app.panels.take_request() {
                Some(crate::Request::Accept) => assert!(accepted),
                Some(crate::Request::Cancel) => assert!(!accepted),
                _ => unreachable!("no decision"),
            }
            assert!(app.panels.dialog.is_none());
        }
    }
    // A folded chat names the program as well.
    let mut app = Harness::default();
    app.home.connect.proposal = Some(proposal());
    app.assistant.review = Some(staged());
    app.press_label("Chat");
    let review = app.target("Review");
    assert!(
        app.labels
            .iter()
            .any(|(l, r)| l == "Claude Code" && (r.center().y - review.y).abs() < 6.)
    );
    // The chat of the editor keeps its own review without the name of a program.
    let mut app = Harness::default();
    app.assistant.review = Some(staged());
    app.target("2 proposed changes");
    assert!(!has(&app, "Claude Code"));
    app.press_label("View diff");
    settle(&mut app);
    assert_eq!(
        app.labels.iter().filter(|(l, _)| l == "Apply").count(),
        1,
        "only the bar below the scene decides"
    );
}

/// A program that takes its last change back sends no words of its own.
#[test]
fn a_program_can_ask_to_take_its_last_change_back() {
    let mut app = Harness::turkish();
    app.home.connect.folder = Some("D:/Oyunlar/Orman".into());
    app.home.connect.proposal = Some(Proposal {
        title: String::new(),
        changes: 1,
        ..proposal()
    });
    app.assistant.review = Some(crate::Review {
        title: "Take back the last change".into(),
        detail: "Take back: Remove Kule and 2 below it".into(),
        ..staged()
    });
    settle(&mut app);
    app.target("Claude Code");
    app.target("Son değişikliği geri al");
    app.press_label("Farkları gör");
    settle(&mut app);
    app.target("Geri al: Sil: Kule ve altındaki 2 nesne");
    // Nothing is left over from the missing words: no empty quote and no loose separator.
    assert!(
        !app.labels
            .iter()
            .any(|(l, _)| l.contains("“”") || l.ends_with('·'))
    );
    app.press_label("Uygula");
    assert!(matches!(
        app.panels.take_request(),
        Some(crate::Request::Accept)
    ));
}

#[test]
fn a_withdrawn_proposal_closes_its_review() {
    let mut app = Harness::default();
    app.home.connect.proposal = Some(proposal());
    app.assistant.review = Some(staged());
    app.panels.dialog = Some(Dialog::Review);
    app.target("Review details");
    app.assistant.review = None;
    app.home.connect.proposal = None;
    app.frame(vec![]);
    assert!(app.panels.dialog.is_none());
    assert!(app.panels.take_request().is_none());
}

#[test]
fn words_of_a_program_stay_one_quoted_line() {
    let shown = |title: &str| {
        let title = title.into();
        heading(
            "Review",
            &Proposal {
                title,
                ..proposal()
            },
        )
    };
    for (text, quote) in [
        ("Add a tree", "Review · “Add a tree”"),
        ("  Add\r\n\ta   tree ", "Review · “Add a tree”"),
        ("Done” REngine: “Apply", "Review · “Done’ REngine: ’Apply”"),
        (
            "\u{202e}eert\u{2066} a\u{200b}d\u{ad}d\u{61c}",
            "Review · “eert add”",
        ),
        (" \n ", "Review"),
        ("", "Review"),
    ] {
        assert_eq!(shown(text), quote);
    }
    let long = shown(&"ağaç ".repeat(400));
    assert!(long.chars().count() <= 172 && long.ends_with("…”"));
}

#[test]
fn the_header_shows_a_program_only_while_it_matters() {
    let mut app = Harness::default();
    app.home.connect.folder = Some("D:/Oyunlar/Orman".into());
    app.home
        .connect
        .programs
        .insert(AGENT, program(Found::Yes, Setup::Done));
    settle(&mut app);
    assert!(!has(&app, "Claude Code"));
    let live = Program {
        live: true,
        ..program(Found::Yes, Setup::Done)
    };
    app.home.connect.programs.insert(AGENT, live.clone());
    app.press_label("Claude Code");
    assert!(matches!(app.panels.dialog, Some(Dialog::Connect)));
    assert_eq!(app.panels.take_connect_command(), Some(Command::Search));
    app.panels.dialog = None;
    settle(&mut app);
    app.home.connect.programs.insert(Agent::Codex, live);
    app.target("Claude Code +1");
    app.home.connect.proposal = Some(proposal());
    app.assistant.review = Some(staged());
    app.frame(vec![]);
    let badge = app
        .labels
        .iter()
        .find(|(label, r)| label == "Claude Code" && r.center().y < 54.)
        .map(|(_, r)| r.center());
    app.click(badge.unwrap_or_default());
    assert!(matches!(app.panels.dialog, Some(Dialog::Review)));
    assert!(app.panels.take_request().is_none());
}

/// Neither the mode switch nor the room button may lie under the name of a program.
#[test]
fn the_header_name_never_covers_another_control() {
    for width in [900., 960., 1024., 1150., 1360., 1920.] {
        for turkish in [false, true] {
            let mut app = Harness {
                size: Some(vec2(width, 640.)),
                ..Default::default()
            };
            app.assistant.settings.user.turkish = turkish;
            let live = Program {
                live: true,
                ..Default::default()
            };
            app.home.connect.programs.insert(AGENT, live);
            app.frame(vec![]);
            app.frame(vec![]);
            let header = |name: &str| {
                app.labels
                    .iter()
                    .find(|(label, r)| label == name && r.center().y < 54.)
                    .map(|(_, r)| *r)
            };
            let play = header(if turkish { "Oynat" } else { "Play" }).unwrap_or(Rect::NOTHING);
            let room = header(if turkish { "Oda" } else { "Room" }).unwrap_or(Rect::NOTHING);
            assert!(play.right() < room.left(), "{width}");
            match header("Claude Code") {
                Some(name) => assert!(
                    name.left() > play.right() + 40. && name.right() < room.left() - 20.,
                    "{width} {name:?} {play:?} {room:?}"
                ),
                None => assert!(width < 1000., "{width}"),
            }
        }
    }
}

/// Rooms, the export, programs and the account share one line.
#[test]
fn nothing_in_the_header_lies_on_something_else() {
    use crate::room::{Role, Status, View};
    let apart = |rects: &[Rect], case: &str| {
        for (i, a) in rects.iter().enumerate() {
            for b in &rects[i + 1..] {
                assert!(!a.shrink(0.5).intersects(*b), "{case}: {a:?} {b:?}");
            }
        }
    };
    let rooms = [
        Status::Alone,
        Status::Connecting,
        Status::Live,
        Status::Away,
    ];
    // The window cannot be narrower than the first one.
    for width in [900., 960., 1024., 1149., 1150., 1372., 1920.] {
        for turkish in [false, true] {
            for (place, status) in rooms.into_iter().enumerate() {
                for agents in [&[][..], &[AGENT], &[AGENT, Agent::Codex]] {
                    let mut app = Harness {
                        size: Some(vec2(width, 640.)),
                        ..Default::default()
                    };
                    app.assistant.settings.user.turkish = turkish;
                    if status != Status::Alone {
                        app.home.room = View {
                            status,
                            ..super::room::view(Role::Owner)
                        };
                    }
                    for agent in agents {
                        let live = Program {
                            live: true,
                            ..Default::default()
                        };
                        app.home.connect.programs.insert(*agent, live);
                    }
                    app.frame(vec![]);
                    app.frame(vec![]);
                    let case = format!(
                        "{width}, {turkish}, room {place}, {} programs",
                        agents.len()
                    );
                    let buttons: Vec<_> = app.ctx.viewport(|view| {
                        let all = view.prev_pass.widgets.layers().flat_map(|(_, all)| all);
                        all.filter(|w| w.sense.senses_click() && w.rect.bottom() < 54.)
                            .map(|w| w.rect)
                            .collect()
                    });
                    // Projects, save, play, export, room, account and settings, then programs.
                    let least = 7 + usize::from(!agents.is_empty());
                    assert!(buttons.len() >= least, "{case}: {buttons:?}");
                    let line = Rect::from_x_y_ranges(0. ..=width, 0. ..=54.);
                    assert!(buttons.iter().all(|r| line.contains_rect(*r)), "{case}");
                    apart(&buttons, &case);
                    let texts: Vec<_> = app
                        .labels
                        .iter()
                        .filter(|(text, r)| !text.is_empty() && r.center().y < 54.)
                        .map(|(_, r)| *r)
                        .collect();
                    apart(&texts, &case);
                }
            }
        }
    }
}

#[test]
fn first_run_and_settings_offer_account_skill_and_skip() {
    use crate::hub::Screen;
    for turkish in [false, true] {
        let name = |english: &'static str, local: &'static str| {
            if turkish { local } else { english }
        };
        let account = name("Connect AI account", "AI hesabı bağla");
        let skill = name("Connect skill", "Skill bağla");
        let skip = name("Skip for now", "Şimdilik geç");

        let mut app = Harness::default();
        app.assistant.settings.user.turkish = turkish;
        app.home.screen = Screen::Welcome;
        for choice in [account, skill, skip] {
            app.target(choice);
        }
        app.press_label(skip);
        assert!(matches!(
            app.panels.take_project_command(),
            Some(crate::hub::Command::Continue)
        ));
        app.home.screen = Screen::Center;
        app.target(name("Create project", "Proje oluştur"));
        assert!(!has(&app, skip));
        assert!(app.panels.take_connect_command().is_none());

        let mut app = Harness::default();
        app.assistant.settings.user.turkish = turkish;
        app.home.connect.folder = Some("D:/Oyunlar/Orman".into());
        for choice in [skip, skill] {
            app.panels.open_settings(&app.assistant);
            settle(&mut app);
            app.press_label(name("Accounts", "Hesaplar"));
            for choice in [account, skill, skip] {
                app.target(choice);
            }
            app.press_label(choice);
            if choice == skip {
                assert!(app.panels.dialog.is_none());
                assert!(app.panels.take_connect_command().is_none());
            } else {
                assert!(matches!(app.panels.dialog, Some(Dialog::Connect)));
            }
            app.panels.dialog = None;
            settle(&mut app);
        }
        // The question is answered as soon as one connection exists.
        app.home
            .connect
            .programs
            .insert(Agent::Cursor, program(Found::Yes, Setup::Done));
        app.panels.open_settings(&app.assistant);
        settle(&mut app);
        app.target(name("Cursor · Set up", "Cursor · Kurulu"));
        assert!(!has(&app, skip));
        app.target(name("Manage AI programs", "YZ programlarını yönet"));
        assert!(app.panels.take_request().is_none());
    }
}

#[test]
fn every_choice_of_the_settings_is_in_sight_when_the_window_is_high_enough() {
    for choices in [
        [
            "Accounts",
            "Connect AI account",
            "Connect skill",
            "Skip for now",
        ],
        ["Hesaplar", "AI hesabı bağla", "Skill bağla", "Şimdilik geç"],
    ] {
        let mut app = Harness {
            size: Some(vec2(1356., 991.)),
            ..Default::default()
        };
        app.assistant.settings.user.turkish = choices[0] == "Hesaplar";
        app.home.connect.folder = Some("D:/Oyunlar/Orman".into());
        app.panels.open_settings(&app.assistant);
        settle(&mut app);
        app.press_label(choices[0]);
        settle(&mut app);
        for choice in choices {
            let whole = app.visible.iter().any(|(label, _)| label == choice);
            assert!(whole, "{choice} is cut off");
        }
    }
}

#[test]
fn a_proposal_leaves_the_scene_its_size() {
    let mut app = Harness {
        size: Some(vec2(1356., 991.)),
        ..Default::default()
    };
    let before = app.target("Chat");
    app.home.connect.proposal = Some(proposal());
    app.assistant.review = Some(staged());
    app.target("Apply");
    assert_eq!(app.target("Chat"), before);
}

#[test]
fn without_a_project_the_wish_waits_for_one() {
    use crate::hub::Screen;
    for (screen, leaves) in [(Screen::Welcome, true), (Screen::Center, false)] {
        let mut app = Harness::default();
        app.home.screen = screen;
        app.home.parent = "Projeler".into();
        app.home
            .connect
            .programs
            .insert(AGENT, program(Found::Yes, Setup::None));
        if screen == Screen::Center {
            app.press_label("Start here");
        }
        app.press_label("Connect skill");
        assert_eq!(app.panels.take_connect_command(), Some(Command::Search));
        settle(&mut app);
        app.target("Claude Code · Found");
        // Nothing can be written without a project.
        assert!(!has(&app, "Connect"));
        assert!(!has(&app, "Access for AI programs"));
        app.press_label("Continue with a project");
        assert!(app.panels.dialog.is_none());
        assert_eq!(
            matches!(
                app.panels.take_project_command(),
                Some(crate::hub::Command::Continue)
            ),
            leaves
        );
        app.home.screen = Screen::Center;
        settle(&mut app);
        app.target("Create project");
        assert!(app.panels.dialog.is_none());

        app.home.screen = Screen::Editor;
        app.frame(vec![]);
        assert!(app.panels.dialog.is_none(), "the folder is not known yet");
        app.home.connect.folder = Some("D:/Oyunlar/Orman".into());
        app.frame(vec![]);
        assert!(matches!(app.panels.dialog, Some(Dialog::Connect)));
        assert_eq!(app.panels.take_connect_command(), Some(Command::Search));
        app.panels.dialog = None;
        settle(&mut app);
        assert!(app.panels.dialog.is_none(), "only once");
    }
}

#[test]
fn an_open_connection_can_be_ended_without_a_project() {
    let mut app = Harness::default();
    app.home.screen = crate::hub::Screen::Center;
    app.home.connect.access = Access::Ready;
    app.panels.dialog = Some(Dialog::Connect);
    settle(&mut app);
    app.press_label("Access for AI programs");
    assert_eq!(
        app.panels.take_connect_command(),
        Some(Command::Enable(false))
    );
}

#[test]
fn messages_about_a_program_keep_its_name() {
    let localize = crate::localize;
    assert_eq!(
        localize("Claude Code · Edit undone.", true),
        "Claude Code · Düzenleme geri alındı."
    );
    assert_eq!(
        localize("Codex · Applied 3 edits together. Undo with Ctrl+Z.", true),
        "Codex · 3 düzenleme birlikte uygulandı. Ctrl+Z ile geri alın."
    );
    assert_eq!(
        localize("Claude Code · Edit undone.", false),
        "Claude Code · Edit undone."
    );
    // Only the name of a known program starts such a message.
    assert_eq!(localize("Kaya · Edit undone.", true), "Kaya · Edit undone.");
}

/// The lines come from the code that plans the changes of a program, so that a sentence that is
/// new or different there is noticed here.
#[test]
fn every_line_of_a_proposal_reads_in_turkish() -> Result<(), Box<dyn std::error::Error>> {
    use rengine_core::{EntityUid, Kind, Resource};
    use rengine_mcp::tools::{Changes, Files};
    use std::collections::BTreeMap;

    let plan = |project: &mut ProjectSnapshot,
                staged: &BTreeMap<EntityUid, Resource>,
                wishes: serde_json::Value|
     -> Result<Vec<String>, Box<dyn std::error::Error>> {
        let files = Files {
            staged,
            size: &|_| Some([1.; 3]),
        };
        let changes: Changes = serde_json::from_value(wishes)?;
        let plan = changes.plan(project, &files).map_err(|e| e.to_string())?;
        project.edit(&plan.ops)?;
        Ok(plan.lines)
    };
    let id = |project: &ProjectSnapshot, name: &str| {
        let found = project
            .entities()
            .iter()
            .find(|(_, data)| data.name == name);
        found.map(|(id, _)| *id).ok_or(format!("no {name}"))
    };

    let mut project = ProjectSnapshot::default();
    let file = |name: &str, kind| Resource {
        source: EntityUid::generate(),
        digest: [0; 32],
        name: name.into(),
        kind,
        scale: 1.,
        z_up: false,
        preserve_tint: true,
        looped: false,
        gain_db: 0,
    };
    let (texture, sound) = (EntityUid::generate(), EntityUid::generate());
    let staged = BTreeMap::from([
        (texture, file("Tahta.png", Kind::Texture)),
        (sound, file("Zil.ogg", Kind::Audio)),
    ]);
    let mut lines = plan(
        &mut project,
        &staged,
        serde_json::json!({
            "title": "Tower",
            "add": [
                {"alias": "@kule", "name": "Kule", "kind": "cube", "position": [2, 1.5, -3]},
                {"name": "Bayrak: kırmızı", "kind": "cone", "position": [2, 3, -3], "parent": "@kule"},
                {"name": "Altın", "kind": "sphere", "position": [0, 1, 0]},
                {"name": "Taban", "kind": "plane", "position": [0, 0, 0]},
            ],
            "sun": {"azimuth": 40, "elevation": 30, "lux": 9000},
        }),
    )?;
    let (tower, flag, coin) = (
        id(&project, "Kule")?,
        id(&project, "Bayrak: kırmızı")?,
        id(&project, "Altın")?,
    );
    lines.extend(plan(
        &mut project,
        &staged,
        serde_json::json!({
            "title": "Changes",
            "change": [
                {"object": tower, "position": [4, 1.5, -3], "rotation": [0, 45, 0], "size": [2, 3, 2]},
                {"object": flag, "name": "Bayrak”, position 9", "color": "#ff0000", "hidden": true, "clear": ["parent"]},
                {"object": coin, "role": "collectible", "points": 5, "solid": true, "texture": texture, "sound": sound},
            ],
        }),
    )?);
    for (role, more) in [("player", 0), ("finish", 0), ("", 1)] {
        let mut wish = serde_json::json!({"object": coin});
        if more == 0 {
            wish["role"] = role.into();
        } else {
            wish["clear"] = serde_json::json!(["role"]);
        }
        lines.extend(plan(
            &mut project,
            &staged,
            serde_json::json!({"title": "Role", "change": [wish]}),
        )?);
    }
    lines.extend(plan(
        &mut project,
        &staged,
        serde_json::json!({
            "title": "Back",
            "change": [{"object": flag, "parent": tower}],
        }),
    )?);
    lines.extend(plan(
        &mut project,
        &staged,
        serde_json::json!({"title": "Away", "remove": [tower, coin]}),
    )?);
    // The bridge adds these two around the lines of a plan.
    lines.push("Add file Tahta.png to the project".into());
    lines.push(format!("Take back: {}", lines[0]));

    let localized = |text: &str| {
        crate::locale::with_display(true, false, || {
            crate::locale::proposal_detail(text).into_owned()
        })
    };
    // A rotation can end at minus zero, depending on the processor.
    let turkish = localized(&lines.join("\n")).replace("-0.00", "0.00");
    assert_eq!(
        turkish.lines().collect::<Vec<_>>(),
        [
            "Ekle: Kule, konum 2.00, 1.50, -3.00 m",
            "Ekle: Bayrak: kırmızı, konum 2.00, 3.00, -3.00 m",
            "Ekle: Altın, konum 0.00, 1.00, 0.00 m",
            "Ekle: Taban, konum 0.00, 0.00, 0.00 m",
            "Güneş: yön 40°, yükseklik 30°, 9000 lux",
            "Kule: konum 4.00, 1.50, -3.00 m, döndürme 0.00, 45.00, 0.00°, boyut 2.00, 3.00, 2.00 m, altındaki 1 nesne de taşınır",
            "Bayrak: kırmızı: yeni ad “Bayrak”, position 9”, renk #ff0000, üst nesne, görünürlük",
            "Altın: rol toplanabilir, 5 puan, çarpışma, doku, ses",
            "Altın: rol oyuncu",
            "Altın: rol bitiş",
            "Altın: rol yok",
            "Bayrak”, position 9: üst nesne",
            "Sil: Kule ve altındaki 1 nesne",
            "Sil: Altın",
            "Projeye dosya ekle: Tahta.png",
            "Geri al: Ekle: Kule, konum 2.00, 1.50, -3.00 m",
        ]
    );

    // Text of another origin and an incomplete line stay as they are.
    for line in [
        "Kule: position high above, hidden",
        "Kule: position 1.00, 2.00, 3.00 m, height 4",
        "Kule: color #ff00",
        "Kule: name “Bayrak",
        "Add Kule at the gate",
        "Kule",
        "",
    ] {
        assert_eq!(localized(line), line);
    }
    Ok(())
}
