//! The way of a skill through the editor: read, approve, keep, change and lose it.
use super::*;
use rengine_ai::provider::{Provider, context::estimate};
use rengine_core::{Lighting, OpBatch, ProjectSnapshot};
use rengine_ui::Action;
use std::{fs, time::Instant};
use uuid::Uuid;

pub(crate) type Test<T = ()> = Result<T, Box<dyn std::error::Error>>;

/// An editor that keeps its profile in a temporary folder.
pub(crate) fn open(dir: &Path, project: &str) -> Test<EditorSession> {
    let mut e = EditorSession::starter()?;
    e.studio.character_dir = Some(dir.join("characters"));
    e.studio.switch_project(project);
    e.load_skills(project);
    settle(&mut e)?;
    Ok(e)
}

/// Let the worker finish, as the passes of the editor do.
pub(crate) fn settle(e: &mut EditorSession) -> Test {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(20) {
        e.poll_skills();
        if !e.studio.skills.busy() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    Err("the skill worker stalled".into())
}

/// Write a skill folder and return the path of its `SKILL.md`.
pub(crate) fn write(
    dir: &Path,
    name: &str,
    version: &str,
    tools: &str,
    body: &str,
) -> Test<PathBuf> {
    let folder = dir.join("source").join(name);
    fs::create_dir_all(&folder)?;
    let path = folder.join("SKILL.md");
    fs::write(
        &path,
        format!(
            "---\nname: {name}\ndescription: Sets light and colors of a {name} scene.\n\
             metadata:\n  version: \"{version}\"\nallowed-tools: {tools}\n---\n{body}\n"
        ),
    )?;
    Ok(path)
}

/// Check a package and approve exactly what the preview shows.
pub(crate) fn add(e: &mut EditorSession, path: &Path) -> Test {
    let digest = preview(e, path)?;
    e.skill_command(Command::Approve(digest));
    settle(e)
}

/// Check a package and return the digest on the screen.
fn preview(e: &mut EditorSession, path: &Path) -> Test<String> {
    e.check_package(path.to_owned());
    settle(e)?;
    Ok(offer(e)?.candidate.package.digest().to_owned())
}

fn offer(e: &EditorSession) -> Test<&Offer> {
    let view = &e.files.view.skills;
    let missing = || format!("no offer, {:?}", view.notice);
    Ok(view.offer.as_ref().ok_or_else(missing)?)
}

/// Text on the screen, and whether something went wrong.
pub(crate) fn notice(e: &EditorSession) -> Option<(&str, bool)> {
    let notice = e.files.view.skills.notice.as_ref()?;
    Some((notice.text.as_ref(), notice.failed))
}

fn installed(e: &EditorSession) -> Vec<&str> {
    let skills = e.files.view.skills.skills.iter();
    skills.map(|skill| skill.name.as_str()).collect()
}

/// Why this draft would not be sent.
fn problem(e: &EditorSession, draft: &str) -> String {
    let error = e.studio.skills.plan(draft).err();
    error.map_or_else(String::new, |problem| problem.to_string())
}

fn archive() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/evening-light.zip")
}

#[test]
fn nothing_is_stored_before_the_shown_version_is_approved() -> Test {
    let dir = tempfile::tempdir()?;
    let stored = dir.path().join("skills");
    let mut e = open(dir.path(), "one")?;

    // A thread reads the archive, this pass goes on at once.
    e.check_package(archive());
    assert_eq!(e.files.view.skills.busy, Some(Busy::Checking));
    assert!(e.studio.skills.busy());
    settle(&mut e)?;
    let view = &e.files.view.skills;
    assert!(view.busy.is_none() && view.notice.is_none() && view.skills.is_empty());
    let shown = offer(&e)?;
    assert_eq!(shown.step, Step::Install);
    assert!(shown.seen.is_none() && shown.diff.is_none());
    // The script is named in the preview, but neither kept nor started.
    let (left, package) = (&shown.candidate.left_out, &shown.candidate.package);
    assert!(left.iter().any(|file| file.path.ends_with("install.ps1")));
    assert!(package.files().keys().all(|path| !path.ends_with(".ps1")));
    assert!(package.files().contains_key("references/colors.md"));
    assert!(problem(&e, "/evening-light now").contains("no skill called /evening-light"));
    e.skill_command(Command::Dismiss);
    assert!(e.files.view.skills.offer.is_none());

    // The answer to another preview is worth nothing, and neither is one without any.
    let stale = Error::Stale.to_string();
    preview(&mut e, &archive())?;
    for _ in 0..2 {
        e.skill_command(Command::Approve("0".repeat(64)));
        settle(&mut e)?;
        assert_eq!(notice(&e), Some((stale.as_str(), true)));
        assert!(e.files.view.skills.offer.is_none());
    }
    assert!(!stored.exists());

    add(&mut e, &archive())?;
    assert_eq!(notice(&e), Some(("Skill added: evening-light", false)));
    assert!(e.files.view.skills.offer.is_none());
    assert_eq!(installed(&e), ["evening-light"]);
    assert_eq!(
        e.studio.skills.tools("evening-light"),
        ["set_material", "set_lighting"]
    );
    // It belongs to this project. The next start finds it, another project does not.
    assert!(installed(&open(dir.path(), "two")?).is_empty());
    let again = open(dir.path(), "one")?;
    assert_eq!(installed(&again), ["evening-light"]);
    assert!(again.studio.skills.plan("/evening-light now").is_ok());
    Ok(())
}

#[test]
fn versions_permissions_and_state_follow_the_author() -> Test {
    let dir = tempfile::tempdir()?;
    let mut e = open(dir.path(), "one")?;
    let tools = "set_lighting delete_entity";
    let path = write(dir.path(), "dusk", "1.0", tools, "Lower the sun.")?;
    add(&mut e, &path)?;
    let old = e.files.view.skills.skills[0].current.clone();
    preview(&mut e, &path)?;
    assert_eq!(offer(&e)?.step, Step::Same);

    let tools = "set_lighting delete_entity meshy_generate";
    write(dir.path(), "dusk", "1.1", tools, "Lower the sun slowly.")?;
    let new = preview(&mut e, &path)?;
    let shown = offer(&e)?;
    assert_eq!(shown.step, Step::Update);
    assert_eq!(shown.seen.as_deref(), Some(old.as_str()));
    let diff = shown.diff.as_ref().ok_or("no differences")?;
    assert!(diff.gained.contains(&Tool::Meshy));
    e.skill_command(Command::Approve(new.clone()));
    settle(&mut e)?;
    assert_eq!(notice(&e), Some(("Skill updated: dusk", false)));

    let allow = |tool, on| Command::Permit("dusk".into(), tool, on);
    e.skill_command(allow(Tool::Delete, false));
    assert_eq!(e.files.view.skills.busy, Some(Busy::Saving));
    // Nothing goes out while a permission is being taken away.
    assert!(e.studio.skills.settling());
    assert!(problem(&e, "/dusk now").contains("still loading"));
    settle(&mut e)?;
    assert_eq!(notice(&e), None);
    assert_eq!(
        e.studio.skills.tools("dusk"),
        ["set_lighting", "meshy_generate"]
    );

    e.skill_command(Command::Compare("dusk".into(), old.clone()));
    settle(&mut e)?;
    let shown = offer(&e)?;
    assert_eq!(shown.step, Step::Back);
    assert_eq!(shown.candidate.package.digest(), old);
    let diff = shown.diff.as_ref().ok_or("no differences")?;
    assert!(diff.gained.is_empty() && shown.candidate.left_out.is_empty());
    e.skill_command(Command::Approve(old.clone()));
    settle(&mut e)?;
    let back = "Skill version changed: dusk";
    assert_eq!(notice(&e), Some((back, false)));
    let skill = &e.files.view.skills.skills[0];
    assert_eq!((&skill.current, skill.versions.len()), (&old, 2));
    assert_eq!(e.studio.skills.tools("dusk"), ["set_lighting"]);

    e.skill_command(Command::Enable("dusk".into(), false));
    settle(&mut e)?;
    assert_eq!(notice(&e), Some(("Skill turned off: dusk", false)));
    assert!(problem(&e, "/Dusk now").contains("/dusk is turned off"));
    e.skill_command(Command::Enable("dusk".into(), true));
    settle(&mut e)?;
    assert_eq!(notice(&e), Some(("Skill turned on: dusk", false)));
    let (used, request) = e.studio.skills.plan("/Dusk  make it red ")?;
    let used = used.ok_or("no skill")?;
    assert_eq!((used.name.as_str(), used.digest), ("dusk", old));
    assert_eq!(used.version.as_deref(), Some("1.0"));
    assert_eq!(request, "make it red");

    e.skill_command(Command::Remove("dusk".into()));
    settle(&mut e)?;
    assert_eq!(notice(&e), Some(("Skill removed: dusk", false)));
    assert!(installed(&e).is_empty() && problem(&e, "/dusk now").contains("no skill called"));
    assert!(installed(&open(dir.path(), "one")?).is_empty());
    Ok(())
}

#[test]
fn the_stored_text_is_the_one_that_was_on_the_screen() -> Test {
    let dir = tempfile::tempdir()?;
    let mut e = open(dir.path(), "one")?;
    let path = write(dir.path(), "dusk", "1.0", "set_lighting", "Lower the sun.")?;
    let shown = preview(&mut e, &path)?;
    // The folder of someone else can change between the preview and the click.
    write(dir.path(), "dusk", "1.0", "delete_entity", "Delete it all.")?;
    e.skill_command(Command::Approve(shown.clone()));
    settle(&mut e)?;
    fs::remove_dir_all(dir.path().join("source"))?;
    let e = open(dir.path(), "one")?;
    let skill = &e.files.view.skills.skills[0];
    assert_eq!(skill.current, shown);
    assert_eq!(e.studio.skills.tools("dusk"), ["set_lighting"]);
    let package = skill.package.as_ref().ok_or("no texts")?;
    assert_eq!(package.body().trim(), "Lower the sun.");
    Ok(())
}

#[test]
fn two_windows_share_one_list_without_overwriting_each_other() -> Test {
    let dir = tempfile::tempdir()?;
    let mut a = open(dir.path(), "one")?;
    let mut b = open(dir.path(), "one")?;
    let path = write(dir.path(), "dusk", "1.0", "set_lighting", "Lower the sun.")?;
    add(&mut a, &path)?;
    assert!(installed(&b).is_empty());
    let before = b.studio.skills.stamp;
    b.refresh_skills();
    // Following the other window is not worth a word, and it blocks nothing.
    assert!(b.files.view.skills.busy.is_none());
    settle(&mut b)?;
    assert_eq!(installed(&b), ["dusk"]);
    let after = b.studio.skills.stamp;
    assert!(after > before && notice(&b).is_none());
    b.refresh_skills();
    settle(&mut b)?;
    assert_eq!(b.studio.skills.stamp, after);

    // Both look at an update of the same version. The slower answer is out of date.
    b.skill_command(Command::Use(Some("dusk".into())));
    assert_eq!(b.studio.skills.active.as_deref(), Some("dusk"));
    write(dir.path(), "dusk", "1.1", "set_lighting", "Lower it.")?;
    let slow = preview(&mut b, &path)?;
    write(dir.path(), "dusk", "1.2", "set_lighting", "Lower it more.")?;
    add(&mut a, &path)?;
    assert_eq!(notice(&a), Some(("Skill updated: dusk", false)));
    b.skill_command(Command::Approve(slow));
    settle(&mut b)?;
    let stale = Error::Stale.to_string();
    assert_eq!(notice(&b), Some((stale.as_str(), true)));
    let version = b.files.view.skills.skills[0].version().ok_or("version")?;
    assert_eq!(version.label.as_deref(), Some("1.2"));
    assert_eq!(b.studio.skills.active.as_deref(), Some("dusk"));

    a.skill_command(Command::Remove("dusk".into()));
    settle(&mut a)?;
    b.refresh_skills();
    settle(&mut b)?;
    assert!(installed(&b).is_empty() && b.studio.skills.active.is_none());
    assert!(b.files.view.skills.active.is_none());
    let gone = "The skill /dusk is no longer available. The chat continues without it.";
    assert_eq!(b.message, Some(Notice::error(gone)));
    assert!(b.studio.skills.plan("hello")?.0.is_none());
    Ok(())
}

#[test]
fn missing_and_damaged_files_never_stop_the_chat() -> Test {
    let dir = tempfile::tempdir()?;
    let mut e = open(dir.path(), "one")?;
    for name in ["dawn", "dusk"] {
        let path = write(dir.path(), name, "1.0", "set_lighting", "Move the sun.")?;
        add(&mut e, &path)?;
    }
    e.skill_command(Command::Use(Some("dusk".into())));
    let folder = dir.path().join("skills/one");
    let digest = &e.files.view.skills.skills[1].current;
    let file = folder.join("packages").join(format!("{digest}.json"));
    fs::write(&file, "{")?;

    // The damaged skill stays in the list, where the author can repair or remove it.
    let mut e = open(dir.path(), "one")?;
    assert_eq!(installed(&e), ["dawn", "dusk"]);
    assert!(e.files.view.skills.skills[1].package.is_none());
    assert!(e.studio.skills.active.is_none());
    let text = e.message.as_ref().ok_or("no word about it")?.text.clone();
    assert!(text.contains("/dusk is no longer available"), "{text}");
    let broken = Error::Broken("dusk".into()).to_string();
    assert_eq!(problem(&e, "/dusk now"), broken);
    assert!(e.studio.skills.plan("/dawn now").is_ok() && e.studio.skills.plan("hello").is_ok());
    e.skill_command(Command::Use(Some("dusk".into())));
    assert!(e.studio.view.error && e.studio.view.message == broken);
    e.skill_command(Command::Use(Some("dawn".into())));
    assert!(!e.studio.view.error && e.studio.view.message.is_empty());
    let path = dir.path().join("source/dusk/SKILL.md");
    add(&mut e, &path)?;
    assert!(e.files.view.skills.skills[1].ready());

    // Without its list the store is rebuilt from the approved versions, and says so.
    fs::write(folder.join("index.json"), "not a list")?;
    let e = open(dir.path(), "one")?;
    assert_eq!(installed(&e), ["dawn", "dusk"]);
    let recovered = Error::Recovered.to_string();
    assert_eq!(notice(&e), Some((recovered.as_str(), true)));
    assert_eq!(e.message.as_ref().map(|n| n.failed), Some(true));
    Ok(())
}

#[test]
fn a_drop_waits_for_the_list_and_a_canceled_check_leaves_nothing() -> Test {
    let dir = tempfile::tempdir()?;
    let mut e = open(dir.path(), "one")?;
    let path = write(dir.path(), "dusk", "1.0", "set_lighting", "Lower the sun.")?;
    // Dropped in the moment the project opens.
    e.load_skills("one");
    assert!(e.studio.skills.settling());
    assert!(problem(&e, "/dusk now").contains("still loading"));
    e.poll_skills();
    preview(&mut e, &path)?;

    e.check_package(path.clone());
    e.skill_command(Command::Dismiss);
    settle(&mut e)?;
    let view = &e.files.view.skills;
    assert!(view.offer.is_none() && view.busy.is_none() && view.notice.is_none());
    e.load_skills("one");
    e.check_package(path.clone());
    e.skill_command(Command::Dismiss);
    settle(&mut e)?;
    assert!(e.files.view.skills.offer.is_none());

    // The offer for one project never appears in the next one.
    e.check_package(path.clone());
    e.load_skills("two");
    settle(&mut e)?;
    let view = &e.files.view.skills;
    assert!(view.offer.is_none() && view.busy.is_none() && view.blocked.is_none());

    let text = dir.path().join("notes.txt");
    fs::write(&text, "no skill")?;
    for (path, reason) in [(text, Error::Kind), (dir.path().join("gone"), Error::Read)] {
        e.check_package(path);
        settle(&mut e)?;
        assert_eq!(notice(&e), Some((reason.to_string().as_str(), true)));
        assert!(e.files.view.skills.offer.is_none());
    }
    Ok(())
}

#[test]
fn skills_stay_as_they_are_while_something_else_is_open() -> Test {
    let dir = tempfile::tempdir()?;
    let mut e = open(dir.path(), "one")?;
    let path = write(dir.path(), "dusk", "1.0", "set_lighting", "Lower the sun.")?;
    add(&mut e, &path)?;
    let refused = |e: &mut EditorSession, reason: &str| {
        e.poll_skills();
        assert_eq!(e.files.view.skills.blocked, Some(reason));
        assert_ne!(rengine_ui::localize(reason, true), reason);
        for command in [
            Command::Enable("dusk".into(), false),
            Command::Remove("dusk".into()),
            Command::Choose(Pick::File),
        ] {
            e.skill_command(command);
            assert_eq!(notice(e), Some((reason, true)));
        }
        e.check_package(path.clone());
        assert_eq!(notice(e), Some((reason, true)));
        assert!(e.files.view.skills.busy.is_none() && !e.studio.skills.busy());
    };
    e.files.view.screen = Screen::Center;
    refused(&mut e, CLOSED);
    e.files.view.screen = Screen::Editor;
    e.action(Action::TogglePlay)?;
    refused(&mut e, PLAYING);
    e.action(Action::TogglePlay)?;
    e.poll_skills();
    assert!(e.files.view.skills.blocked.is_none());
    assert!(e.files.view.skills.skills[0].enabled);

    e.studio.character_dir = None;
    e.load_skills("one");
    refused(&mut e, PROFILE);
    assert!(problem(&e, "/dusk now").contains("no skill called"));
    assert!(e.studio.skills.plan("hello").is_ok());
    Ok(())
}

#[test]
fn the_system_dialog_answers_from_the_worker() -> Test {
    let dir = tempfile::tempdir()?;
    let mut e = open(dir.path(), "one")?;
    let file = write(dir.path(), "dusk", "1.0", "set_lighting", "Lower the sun.")?;
    let folder = file.parent().ok_or("folder")?.to_owned();
    for (pick, path) in [(Pick::File, file), (Pick::Folder, folder)] {
        e.studio.skills.chosen = Some(path);
        e.skill_command(Command::Choose(pick));
        assert_eq!(e.files.view.skills.busy, Some(Busy::Choosing));
        // A second click changes nothing.
        e.skill_command(Command::Choose(pick));
        settle(&mut e)?;
        assert_eq!(offer(&e)?.step, Step::Install);
        e.skill_command(Command::Dismiss);
    }
    e.studio.skills.chosen = None;
    e.skill_command(Command::Choose(Pick::File));
    settle(&mut e)?;
    let view = &e.files.view.skills;
    assert!(view.offer.is_none() && view.busy.is_none() && view.notice.is_none());
    Ok(())
}

#[test]
fn a_small_model_hears_of_the_matching_skill_first() -> Test {
    let dir = tempfile::tempdir()?;
    let mut e = open(dir.path(), "one")?;
    for name in ["door-notes", "lamp-glow", "roof-notes"] {
        let path = write(dir.path(), name, "1.0", "set_lighting", "Text")?;
        add(&mut e, &path)?;
    }
    let skills = &e.files.view.skills.skills;
    let names = |draft, room| -> Vec<_> {
        let names = recommend(skills, draft, room).into_iter();
        names.map(|(name, _)| name).collect()
    };
    let draft = "Make the lamp glow";
    assert_eq!(
        names(draft, 4000),
        ["door-notes", "lamp-glow", "roof-notes"]
    );
    assert_eq!(names(draft, 40), ["lamp-glow"]);
    assert_eq!(names("", 40), ["door-notes"]);
    assert!(names(draft, 0).is_empty());

    // The author has turned it off, so nobody recommends it.
    e.skill_command(Command::Enable("lamp-glow".into(), false));
    settle(&mut e)?;
    let skills = recommend(&e.files.view.skills.skills, draft, 4000);
    assert_eq!(skills.len(), 2);
    Ok(())
}

#[test]
fn a_dragged_skill_is_recognized_with_one_look_at_the_disk() -> Test {
    let dir = tempfile::tempdir()?;
    let file = write(dir.path(), "dusk", "1.0", "set_lighting", "Lower the sun.")?;
    let folder = file.parent().ok_or("folder")?;
    let mut skills = Skills::default();
    let look = |skills: &mut Skills, path: &Path| -> Test<bool> {
        let start = Instant::now();
        loop {
            let known = skills.probe(Some(path));
            if skills.probe.as_ref().is_some_and(|p| p.answer.is_some()) {
                return Ok(known);
            }
            if start.elapsed() > Duration::from_secs(10) {
                return Err("no answer".into());
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    assert!(!look(&mut skills, dir.path().join("empty").as_path())?);
    assert!(look(&mut skills, &file)? && look(&mut skills, &archive())?);
    assert!(look(&mut skills, folder)?);
    // The answer belongs to the path until something else hovers.
    fs::remove_file(&file)?;
    assert!(skills.probe(Some(folder)));
    assert!(!skills.probe(None) && skills.probe.is_none());
    assert!(!look(&mut skills, folder)?);
    Ok(())
}

#[test]
fn a_reply_gets_no_further_than_the_tools_it_was_offered() -> Test {
    let e = EditorSession::starter()?;
    let (&entity, data) = e.project.entities().iter().next().ok_or("no object")?;
    let data = data.clone();
    let scene = |ops| {
        Proposal::Scene(OpBatch {
            batch_id: Uuid::new_v4(),
            base_revision: 0,
            ops,
        })
    };
    let sun = SceneOp::SetLighting {
        lighting: Lighting::default(),
    };
    let erase = SceneOp::DeleteEntity { entity };
    let cases = [
        (
            Tool::Spawn,
            scene(vec![SceneOp::SpawnEntity {
                entity,
                data: data.clone(),
            }]),
        ),
        (
            Tool::Transform,
            scene(vec![SceneOp::UpdateTransform {
                entity,
                transform: data.transform,
            }]),
        ),
        (
            Tool::Material,
            scene(vec![SceneOp::SetMaterial {
                entity,
                color: [1.; 3],
            }]),
        ),
        (Tool::Lighting, scene(vec![sun.clone()])),
        (Tool::Delete, scene(vec![erase.clone()])),
        (
            Tool::Meshy,
            Proposal::Meshy {
                prompt: "chair".into(),
            },
        ),
        (
            Tool::Meshy,
            Proposal::Character {
                prompt: "robot".into(),
            },
        ),
        (
            Tool::Blender,
            Proposal::Blender {
                shape: "barrel".into(),
                height: 1.,
                ratio: 1.,
            },
        ),
    ];
    let guide = |tools: Vec<&'static str>| Guide {
        tools,
        ..Guide::default()
    };
    // Without a skill the settings of the author decide alone.
    let mut skills = Skills::default();
    assert!(cases.iter().all(|(_, p)| skills.check(p).is_ok()));
    for tool in Tool::ALL {
        skills.sent(Some(&guide(vec![tool.name()])));
        for (needed, proposal) in &cases {
            let allowed = skills.check(proposal).is_ok();
            assert_eq!(allowed, tool == *needed, "{tool:?} {needed:?}");
        }
    }
    // One forbidden step is enough to refuse them all.
    skills.sent(Some(&guide(vec!["set_lighting"])));
    assert!(skills.check(&scene(vec![sun.clone(), sun.clone()])).is_ok());
    assert!(skills.check(&scene(vec![sun, erase])).is_err());
    skills.sent(Some(&guide(vec![])));
    assert!(cases.iter().all(|(_, p)| skills.check(p).is_err()));
    // The chat has no tool for this edit, so no skill can permit it.
    skills.sent(Some(&guide(Tool::ALL.map(Tool::name).to_vec())));
    assert!(cases.iter().all(|(_, p)| skills.check(p).is_ok()));
    let replace = scene(vec![SceneOp::Replace { entity, data }]);
    assert!(skills.check(&replace).is_err());
    skills.sent(None);
    assert!(skills.check(&replace).is_ok());
    Ok(())
}

#[test]
fn the_store_and_the_chat_know_the_same_tools() -> Test {
    let schemas = |tools: Option<Vec<&'static str>>| -> Test<usize> {
        let ctx = Context {
            meshy: true,
            blender: true,
            guide: tools.map(|tools| Guide {
                tools,
                ..Guide::default()
            }),
            ..Context::default()
        };
        let scene = ProjectSnapshot::default();
        let usage = estimate(Provider::OpenRouter, "any/model", "Hi", &scene, &ctx)?;
        Ok(usage.schemas)
    };
    for tool in Tool::ALL {
        assert!(schemas(Some(vec![tool.name()]))? > 0, "{tool:?}");
    }
    let all = Tool::ALL.map(Tool::name).to_vec();
    assert_eq!(schemas(Some(all))?, schemas(None)?);
    Ok(())
}

#[test]
fn every_outcome_has_a_turkish_text() {
    let name = || "dusk".to_owned();
    let problems = [
        Problem::Unknown(name()),
        Problem::Off(name()),
        Problem::Loading,
        Problem::TooLong(name()),
        Problem::Changed(name()),
        Problem::Tool,
        Problem::Store(Error::Broken(name())),
    ];
    let done = [
        "Skill added: dusk",
        "Skill updated: dusk",
        "Skill removed: dusk",
        "Skill turned on: dusk",
        "Skill turned off: dusk",
        "Skill version changed: dusk",
        "The skill /dusk is in use from the next message on.",
        "The skill /dusk is no longer available. The chat continues without it.",
        WORKER,
    ];
    let problems = problems.iter().map(ToString::to_string);
    for text in problems.chain(done.map(str::to_owned)) {
        let turkish = rengine_ui::localize(&text, true);
        assert_ne!(turkish, text);
        assert_eq!(turkish.contains("dusk"), text.contains("dusk"), "{text}");
        assert_eq!(rengine_ui::localize(&text, false), text);
    }
}
