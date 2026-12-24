//! External AI programs in a room. A program works for one person and has the rights of that
//! person there. Everything between the two editors takes the real way.

use rengine_export::{Settings, Target};
use rengine_mcp::{
    Agent,
    link::Reply,
    tools::{
        Answer, Refusal,
        answer::{Decision, Preview, State},
    },
};
use rengine_ui::{connect::What, export::Command as Export, localize};
use serde_json::{Value, json};

use super::*;
use crate::{
    bridge::tests::{ask, open, trust},
    skills::tests as skills,
};

const AGENT: Agent = Agent::Codex;
const LEAF: &str = "#1acc33";
const LEMON: &str = "#cccc33";

/// Both are in a room, and Ada connected a program to her copy of the project.
fn connected(role: Role) -> Check<(Pair, [EntityUid; 2])> {
    let (mut pair, cubes) = Pair::new(role)?;
    trust(&mut pair.b.e, AGENT);
    Ok((pair, cubes))
}

fn paint(objects: &[EntityUid], color: &str) -> Value {
    let change = objects
        .iter()
        .map(|id| json!({"object": id, "color": color}));
    json!({"title": "Boya", "change": change.collect::<Vec<_>>()})
}

fn propose(desk: &mut Desk, changes: Value) -> Check<Preview> {
    match ask(&mut desk.e, AGENT, "preview_changes", changes)?? {
        Answer::Preview(preview) => Ok(preview),
        other => Err(format!("no preview: {other:?}").into()),
    }
}

/// What the program hears about its preview.
fn heard(desk: &mut Desk, preview: &Preview) -> Check<State> {
    let question = json!({"preview": preview.preview});
    match ask(&mut desk.e, AGENT, "apply_preview", question)?? {
        Answer::Decision(Decision { state, .. }) => Ok(state),
        other => Err(format!("no decision: {other:?}").into()),
    }
}

/// The person looked at the preview and presses the button.
fn approve(desk: &mut Desk) {
    desk.e.proposal_drawn();
    desk.e.request(Ask::Accept);
}

#[test]
fn an_approved_change_of_a_program_reaches_everyone_and_takes_nothing_back() -> Check {
    let (mut pair, [cube, other]) = connected(Role::Editor)?;
    let ada = pair.b.me()?;
    let (first, chat) = (pair.b.color(cube), pair.b.e.studio.view.chat.len());
    // Programs ask between two frames. The red of Samet is already on this computer, but only
    // the next frame brings it into the project.
    pair.a.act(Action::Color(other, RED))?;
    pair.a.settle()?;
    thread::sleep(Duration::from_millis(100));
    let preview = propose(&mut pair.b, paint(&[cube], LEAF))?;
    assert_ne!(pair.b.color(other), Some(RED));
    pair.until("Samet sees no proposal", |a, b| {
        a.room().person(ada).is_some_and(|p| p.proposal == 1) && b.color(other) == Some(RED)
    })?;
    let shown = pair.b.e.studio.preview().ok_or("no proposal")?.entities();
    let (leaf, kept) = (shown[&cube].color, shown[&other].color);
    assert!(Some(leaf) != first && kept == RED);
    assert_eq!(heard(&mut pair.b, &preview)?, State::Waiting);
    assert_eq!(pair.a.color(cube), first);

    approve(&mut pair.b);
    let done = "Codex · Applied one edit. Undo with Ctrl+Z.";
    assert_eq!(pair.b.message(), done);
    assert_eq!(heard(&mut pair.b, &preview)?, State::Applied);
    pair.agree()?;
    let colors = |desk: &Desk| (desk.color(cube), desk.color(other));
    assert_eq!(colors(&pair.a), (Some(leaf), Some(RED)));
    // The conversation with the assistant knows nothing about it.
    assert_eq!(pair.b.e.studio.view.chat.len(), chat);

    // In a room only the person takes something back, and then for everyone.
    let undo = ask(&mut pair.b.e, AGENT, "undo_change", json!({}))?;
    assert!(
        matches!(&undo, Err(Refusal::Busy(why)) if why.contains("shared room")),
        "{undo:?}"
    );
    pair.b.act(Action::Undo)?;
    pair.agree()?;
    assert_eq!(colors(&pair.a), (first, Some(RED)));
    Ok(())
}

#[test]
fn a_program_of_someone_who_may_only_watch_changes_nothing() -> Check {
    let (mut pair, [cube, _]) = connected(Role::Viewer)?;
    let ada = pair.b.me()?;
    let before = digest(&pair.b.e.project);
    let incoming = pair.b.e.files.folder.join("incoming");
    fs::create_dir_all(&incoming)?;
    fs::copy(fixture(CRYSTAL), incoming.join("Kristal.gltf"))?;
    for (tool, wish) in [
        ("preview_changes", paint(&[cube], LEAF)),
        ("import_file", json!({"file": "Kristal.gltf"})),
    ] {
        let refused = ask(&mut pair.b.e, AGENT, tool, wish)?;
        assert!(
            matches!(&refused, Err(Refusal::Busy(why)) if why.contains("only look around")),
            "{tool}: {refused:?}"
        );
    }
    assert!(pair.b.e.studio.preview().is_none());
    // To look and to play changes nothing.
    for tool in ["read_scene", "start_play", "stop_play"] {
        let answer = ask(&mut pair.b.e, AGENT, tool, json!({}))?;
        assert!(answer.is_ok(), "{tool}: {answer:?}");
    }

    // The permission can also end while a preview is open.
    pair.a.command(Command::Role(ada, Role::Editor));
    pair.until("Ada still only watches", |_, b| !b.room().view_only())?;
    let preview = propose(&mut pair.b, paint(&[cube], LEAF))?;
    pair.a.command(Command::Role(ada, Role::Viewer));
    pair.until("Ada still edits", |_, b| b.room().view_only())?;
    approve(&mut pair.b);
    assert_eq!(pair.b.message(), VIEWER);
    assert_eq!(heard(&mut pair.b, &preview)?, State::Waiting);
    pair.b.e.request(Ask::Cancel);
    assert_eq!(heard(&mut pair.b, &preview)?, State::Dismissed);
    pair.agree()?;
    assert_eq!(digest(&pair.a.e.project), before);
    Ok(())
}

#[test]
fn a_program_waits_for_an_object_in_the_hand_of_someone_else() -> Check {
    let (mut pair, [cube, _]) = connected(Role::Editor)?;
    let mut goal = pair.a.place(cube)?;
    goal.translation[0] += 2.;
    pair.a.drag = Some((cube, goal));
    pair.until("Ada does not see the drag", |_, b| {
        b.e.camera.taken.contains(&cube)
    })?;
    let preview = propose(&mut pair.b, paint(&[cube], LEAF))?;
    approve(&mut pair.b);
    assert_eq!(pair.b.message(), "Samet is moving Cube 01 right now.");
    assert_eq!(heard(&mut pair.b, &preview)?, State::Waiting);
    pair.a.drag = None;
    pair.until("the object stays taken", |_, b| b.e.camera.taken.is_empty())?;
    approve(&mut pair.b);
    assert_eq!(heard(&mut pair.b, &preview)?, State::Applied);
    let leaf = pair.b.color(cube);
    pair.agree()?;
    assert_eq!(pair.a.color(cube), leaf);
    Ok(())
}

#[test]
fn a_program_hears_how_a_conflict_ends() -> Check {
    let (mut pair, [cube, other]) = connected(Role::Editor)?;
    let chat = pair.b.e.studio.view.chat.len();
    for (mine, color, samet) in [(true, LEAF, RED), (false, LEMON, BLUE)] {
        let kept = pair.b.color(other);
        let preview = propose(&mut pair.b, paint(&[cube, other], color))?;
        // Samet decides about one of the two objects before Ada does.
        pair.a.act(Action::Color(cube, samet))?;
        pair.until("the color of Samet is missing", |_, b| {
            b.color(cube) == Some(samet)
        })?;
        approve(&mut pair.b);
        // The card of the room asks now, not a second message.
        assert_eq!(pair.b.message(), "");
        pair.until("Ada is not asked", |_, b| b.room().card.is_some())?;
        assert_eq!(heard(&mut pair.b, &preview)?, State::Waiting);
        assert_eq!(pair.b.color(other), kept);

        pair.b.command(Command::Settle(mine));
        let end = if mine {
            State::Applied
        } else {
            State::Dismissed
        };
        assert_eq!(heard(&mut pair.b, &preview)?, end);
        let event = &pair.b.e.files.view.connect.recent[0];
        assert_eq!((event.what, event.refused), (What::Applied, !mine));
        pair.agree()?;
        if mine {
            assert!(pair.a.color(cube) != Some(samet) && pair.a.color(cube) == pair.a.color(other));
        } else {
            let colors = (pair.a.color(cube), pair.a.color(other));
            assert_eq!(colors, (Some(samet), kept));
        }
    }

    // Nothing is left of a proposal whose only object is gone.
    let preview = propose(&mut pair.b, paint(&[cube], LEAF))?;
    pair.a.act(Action::Delete(cube))?;
    pair.until("the proposal survives", |_, b| {
        b.e.studio.preview().is_none()
    })?;
    let gone =
        "Codex · Others changed the same objects, so this proposal no longer fits. Ask again.";
    assert_eq!(pair.b.message(), gone);
    assert_ne!(localize(gone, true), gone);
    assert_eq!(heard(&mut pair.b, &preview)?, State::Dismissed);
    // None of this is a part of the conversation with the assistant.
    assert_eq!(pair.b.e.studio.view.chat.len(), chat);
    pair.agree()
}

/// Whether a file below this folder contains the words.
fn holds(folder: &Path, words: &str) -> io::Result<bool> {
    for entry in fs::read_dir(folder)? {
        let path = entry?.path();
        let found = if path.is_dir() {
            holds(&path, words)?
        } else {
            // A file that is in use belongs to the room and is written again later.
            let bytes = fs::read(&path).unwrap_or_default();
            bytes
                .windows(words.len())
                .any(|part| part == words.as_bytes())
        };
        if found {
            return Ok(true);
        }
    }
    Ok(false)
}

#[test]
fn a_file_of_a_program_reaches_everyone_but_nothing_around_it_does() -> Check {
    const AROUND: &str = "nur-hier-91c4";
    let (mut pair, _) = connected(Role::Editor)?;
    let ada = pair.b.me()?;
    let folder = pair.b.e.files.folder.clone();
    for name in [
        ".mcp.json",
        ".claude/skills/rengine/SKILL.md",
        ".codex/config.toml",
        ".cursor/mcp.json",
        ".agents/skills/rengine/SKILL.md",
        "incoming/Notlar.txt",
        "rooms/key.json",
        "skills/boss/SKILL.md",
    ] {
        let file = folder.join(name);
        fs::create_dir_all(file.parent().ok_or("no folder")?)?;
        fs::write(file, AROUND)?;
    }
    fs::copy(
        fixture(CRYSTAL),
        folder.join("incoming").join("Kristal.gltf"),
    )?;
    let wish = json!({"file": "Kristal.gltf"});
    let Answer::File(file) = ask(&mut pair.b.e, AGENT, "import_file", wish)?? else {
        return Err("no file".into());
    };
    let place = json!({"title": "Kristal", "place": [{"file": file.id, "ground": [3, 0, 3]}]});
    let preview = propose(&mut pair.b, place)?;
    pair.until("Samet sees no proposal", |a, _| {
        a.room().person(ada).is_some_and(|p| p.proposal > 0)
    })?;
    assert!(pair.a.e.project.resources().is_empty());

    approve(&mut pair.b);
    assert_eq!(heard(&mut pair.b, &preview)?, State::Applied);
    let new = preview.created.first().ok_or("nothing new")?.id;
    pair.until("the file is missing", |a, b| {
        let both =
            |desk: &Desk| desk.e.project.resources().len() == 1 && desk.has(new) && complete(desk);
        both(a) && both(b)
    })?;
    pair.agree()?;
    assert!(holds(pair.b.dir.path(), AROUND)?);
    assert!(!holds(pair.a.dir.path(), AROUND)?);
    Ok(())
}

/// The project center, a later start of REngine, an external program and a room.
#[test]
fn every_way_to_a_project_brings_its_own_skills_choices_and_programs() -> Check {
    let (mut pair, _) = Pair::apart()?;
    let desk = &mut pair.b;
    let mut known = vec![];
    for (name, skill, app) in [("Own", "dusk", "4801"), ("Kale", "fog", "4802")] {
        desk.create(name)?;
        let path = skills::write(desk.dir.path(), skill, "1.0", "set_lighting", "Be calm.")?;
        skills::add(&mut desk.e, &path)?;
        desk.e.export_command(Export::Close(Settings {
            steam_app: app.into(),
            ..Settings::default()
        }));
        trust(&mut desk.e, AGENT);
        known.push((desk.e.files.folder.clone(), desk.e.files.id, skill, app));
        desk.project(hub::Command::Center)?;
    }
    let names = |desk: &Desk| -> Vec<String> {
        let skills = desk.e.files.view.skills.skills.iter();
        skills.map(|skill| skill.name.clone()).collect()
    };
    let app = |desk: &Desk| desk.e.export.check_for(Target::Steam).1.steam_app;
    let mut panels = Panels::default();
    for way in 0..3 {
        for (folder, id, skill, number) in &known {
            if way != 1 && desk.e.files.view.screen == Screen::Editor {
                desk.project(hub::Command::Center)?;
            }
            match way {
                0 => desk.project(hub::Command::Open(folder.clone(), None))?,
                1 => desk.e.open_outside(folder, &mut panels),
                _ => {
                    let reply = open(&mut desk.e, AGENT, *id)?;
                    assert!(matches!(reply, Reply::Status(_)), "{reply:?}");
                }
            }
            assert_eq!(desk.e.files.folder, *folder, "{way}");
            skills::settle(&mut desk.e)?;
            assert_eq!(names(desk), [*skill], "{way}");
            assert_eq!(app(desk), *number, "{way}");
            assert!(desk.e.files.view.export.report.is_none());
            assert!(!desk.e.room.active() && desk.room().status == Status::Alone);
            assert!(ask(&mut desk.e, AGENT, "read_scene", json!({}))?.is_ok());
        }
    }

    // The copy of a room is a project of its own. Nothing of the other one comes along.
    pair.open()?;
    let link = pair.invite(Role::Editor)?;
    pair.join(&link)?;
    skills::settle(&mut pair.b.e)?;
    assert!(names(&pair.b).is_empty() && app(&pair.b).is_empty());
    let foreign = ask(&mut pair.b.e, AGENT, "read_scene", json!({}))?;
    assert_eq!(foreign.err(), Some(Refusal::NotConnected(AGENT)));

    // A program can open its project in the step after the center. The room must not see it.
    let shared = digest(&pair.a.e.project);
    let (folder, id, ..) = &known[0];
    pair.b.project(hub::Command::Center)?;
    open(&mut pair.b.e, AGENT, *id)?;
    assert_eq!(pair.b.e.files.folder, *folder);
    pair.until("Ada did not leave", |a, _| a.room().online().count() == 1)?;
    assert_eq!(digest(&pair.a.e.project), shared);
    skills::settle(&mut pair.b.e)?;
    assert_eq!(names(&pair.b), ["dusk"]);
    Ok(())
}
