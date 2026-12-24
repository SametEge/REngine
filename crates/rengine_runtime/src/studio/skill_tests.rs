//! Skills in the chat: called, measured, sent, recorded and kept within their limits.
use super::*;
use crate::skills::{
    Problem,
    tests::{Test, add, notice, open, settle, write},
};
use provider::{chat::Answer, context::Usage, profiles::Profile};
use rengine_core::Lighting;
use rengine_ui::{Attachments, skills::Command};
use std::{
    fs,
    path::Path,
    sync::mpsc::{Receiver, channel},
};

const TOOLS: &str = "set_lighting delete_entity";

/// An editor with the skill `dusk` and an account that a fixture answers for.
fn editor(dir: &Path) -> Test<(EditorSession, Receiver<(Uuid, String)>)> {
    let mut e = open(dir, "one")?;
    let path = write(dir, "dusk", "1.0", TOOLS, "Lower the sun.")?;
    add(&mut e, &path)?;
    let provider = Provider::OpenAi;
    let row = Profile::new("Test".into(), provider, provider.default_model().into());
    let s = &mut e.studio;
    s.verified_model(provider, row.model.clone())?;
    s.view.accounts.active = Some(row.id);
    s.view.accounts.rows.push(row);
    s.view.shared.push(provider);
    let (sender, sent) = channel();
    s.accounts.fixture = Some(sender);
    s.runtime = Some(tokio::runtime::Builder::new_current_thread().build()?);
    Ok((e, sent))
}

/// A local model with a small context, which nobody connects to.
fn local(e: &mut EditorSession, limit: usize) -> Test {
    let model = "local-test".to_owned();
    let s = &mut e.studio;
    s.view.accounts.active = None;
    s.view.settings.project.provider = Provider::Compatible;
    s.view.settings.project.model.clone_from(&model);
    s.verified_model(Provider::Compatible, model.clone())?;
    let limits = &mut s.view.preferences.limits;
    limits.retain(|(_, other, _)| *other != model);
    limits.push((Provider::Compatible, model, limit));
    Ok(())
}

fn ask(e: &mut EditorSession, text: &str) -> Result<()> {
    e.dispatch(Request::Ask(text.into(), Attachments::default()))
}

/// Send a message, return what the provider would read and take the answer.
fn send(e: &mut EditorSession, sent: &Receiver<(Uuid, String)>, text: &str) -> Test<String> {
    ask(e, text)?;
    let runtime = e.studio.runtime.as_ref().ok_or("no runtime")?;
    runtime.block_on(tokio::task::yield_now());
    e.poll_studio();
    assert!(!e.studio.active());
    Ok(sent.try_recv()?.1)
}

fn detached() -> Attachments {
    Attachments {
        scene: false,
        selection: false,
        pins: vec![],
    }
}

fn usage(e: &mut EditorSession, draft: &str) -> Test<Usage> {
    e.refresh_context(draft, &detached());
    Ok(e.studio.view.meter.as_ref().ok_or("no meter")?.usage)
}

#[test]
fn a_called_skill_goes_out_as_data_and_stays_for_the_conversation() -> Test {
    let dir = tempfile::tempdir()?;
    let (mut e, sent) = editor(dir.path())?;
    let request = send(&mut e, &sent, "/dusk Make it evening")?;
    assert_eq!(request, "Make it evening");
    // The chat keeps what the author wrote, and which version went out with it.
    let chat = &e.studio.view.chat;
    assert_eq!(chat[0].text, "/dusk Make it evening");
    let used = chat[0].skill.clone().ok_or("no skill")?;
    assert_eq!(
        (used.name.as_str(), used.version.as_deref()),
        ("dusk", Some("1.0"))
    );
    assert_eq!(used.digest, e.files.view.skills.skills[0].current);
    assert!(chat[1].text == "Fixture answer" && chat[1].skill.is_none());

    assert_eq!(e.studio.skills.active.as_deref(), Some("dusk"));
    let request = send(&mut e, &sent, "A little brighter")?;
    assert_eq!(request, "A little brighter");
    assert_eq!(e.studio.view.chat[2].skill.as_ref(), Some(&used));
    let ctx = e.prepare_context("And now?", &detached(), false)?;
    let guide = ctx.guide.ok_or("no guide")?;
    assert_eq!(guide.name, "dusk");
    assert_eq!(guide.instructions.trim(), "Lower the sun.");
    assert_eq!(guide.tools, ["set_lighting", "delete_entity"]);
    // A chat with a skill does not hear of others.
    assert!(ctx.catalog.is_empty());

    e.skill_command(Command::Use(None));
    send(&mut e, &sent, "Thanks")?;
    assert!(e.studio.view.chat[4].skill.is_none());
    let ctx = e.prepare_context("And now?", &detached(), false)?;
    assert!(ctx.guide.is_none());
    assert_eq!(ctx.catalog.len(), 1);
    assert_eq!(ctx.catalog[0].0, "dusk");
    Ok(())
}

#[test]
fn a_skill_that_cannot_be_used_sends_nothing() -> Test {
    let dir = tempfile::tempdir()?;
    let (mut e, sent) = editor(dir.path())?;
    let refused = |e: &mut EditorSession, text: &str, reason: &str| -> Test {
        let error = ask(e, text).err().ok_or("it was sent")?;
        assert_eq!(error.to_string(), reason);
        assert!(e.studio.job.is_none() && e.studio.view.chat.is_empty());
        assert!(e.studio.skills.active.is_none());
        Ok(())
    };
    refused(
        &mut e,
        "/dawn now",
        "There is no skill called /dawn here. Open Skills to see the installed ones.",
    )?;
    e.skill_command(Command::Enable("dusk".into(), false));
    let saving = "Skills are still loading. Try again in a moment.";
    refused(&mut e, "/dusk now", saving)?;
    settle(&mut e)?;
    let off = "The skill /dusk is turned off. Turn it on under Skills.";
    refused(&mut e, "/DUSK now", off)?;
    assert!(sent.try_recv().is_err());
    // A path, a fraction and the skills of the editor are ordinary messages.
    for text in [
        "/meshy a chair",
        "/blender a barrel",
        "/usr/bin is a path",
        "1/2 of it",
    ] {
        assert_eq!(send(&mut e, &sent, text)?, text);
        assert!(e.studio.skills.active.is_none());
    }
    Ok(())
}

#[test]
fn a_name_alone_only_chooses_the_skill() -> Test {
    let dir = tempfile::tempdir()?;
    let (mut e, sent) = editor(dir.path())?;
    ask(&mut e, "/dusk ")?;
    assert_eq!(e.studio.skills.active.as_deref(), Some("dusk"));
    let text = "The skill /dusk is in use from the next message on.";
    assert_eq!(e.studio.view.message, text);
    assert!(e.studio.job.is_none() && e.studio.view.chat.is_empty());
    assert!(sent.try_recv().is_err());
    e.poll_skills();
    assert_eq!(e.files.view.skills.active.as_deref(), Some("dusk"));
    Ok(())
}

#[test]
fn a_skill_uses_the_room_there_is_and_is_never_cut_short() -> Test {
    let dir = tempfile::tempdir()?;
    let (mut e, _) = editor(dir.path())?;
    let body = "Read [a](references/a.md), [b](references/b.md) and [c](references/c.md).";
    let path = write(dir.path(), "dawn", "1.0", TOOLS, body)?;
    let folder = path.parent().ok_or("folder")?;
    fs::create_dir_all(folder.join("references"))?;
    for name in ["a", "b", "c"] {
        let text = format!("{name} ").repeat(900);
        fs::write(folder.join(format!("references/{name}.md")), text)?;
    }
    add(&mut e, folder)?;
    let a = detached();
    local(&mut e, 32_768)?;
    let guide = |e: &mut EditorSession| -> Test<_> {
        let ctx = e.prepare_context("/dawn Go", &detached(), false)?;
        Ok(ctx.guide.ok_or("no guide")?)
    };
    let whole = guide(&mut e)?;
    assert_eq!((whole.files.len(), whole.waiting.len()), (3, 0));
    assert_eq!(whole.files[0].0, "references/a.md");

    // Half of a small context belongs to the skill, and the last file has to wait.
    local(&mut e, 4096)?;
    let small = guide(&mut e)?;
    assert_eq!(small.files.len(), 2);
    assert_eq!(small.waiting, ["references/c.md"]);
    assert_eq!(small.instructions, whole.instructions);
    let used = usage(&mut e, "/dawn Go")?;
    let window = e.studio.view.meter.as_ref().ok_or("no meter")?.window;
    assert!(used.skills >= small.tokens() && used.used() <= window.capacity());

    // Instructions that do not fit are refused as a whole, with the reason.
    let long = "Keep the sun low. ".repeat(700);
    let path = write(dir.path(), "noon", "1.0", TOOLS, &long)?;
    add(&mut e, &path)?;
    let error = e.prepare_context("/noon Go", &a, false).err();
    let error = error.ok_or("it was prepared")?.to_string();
    assert_eq!(error, Problem::TooLong("noon".into()).to_string());
    assert!(usage(&mut e, "/noon Go")?.used() > window.capacity());
    // The same skill works with a model that has room for it.
    local(&mut e, 32_768)?;
    let ctx = e.prepare_context("/noon Go", &a, false)?;
    let sent = ctx.guide.ok_or("no guide")?.instructions;
    assert_eq!(sent.trim(), long.trim());
    Ok(())
}

#[test]
fn a_summary_that_saves_nothing_does_not_hold_a_message_back() -> Test {
    let dir = tempfile::tempdir()?;
    let (mut e, _) = editor(dir.path())?;
    local(&mut e, 4096)?;
    let long = "Keep the sun low. ".repeat(260);
    let path = write(dir.path(), "noon", "1.0", TOOLS, &long)?;
    add(&mut e, &path)?;
    for n in 0..6 {
        let role = [provider::chat::Role::User, provider::chat::Role::Assistant][n % 2];
        // A summary has to keep the objects, so it is longer than these lines.
        let objects = (0..2).map(|_| (EntityUid::generate(), "Lamp".into()));
        e.studio.view.chat.push(provider::chat::Entry {
            provider: Provider::Compatible,
            role,
            title: "You".into(),
            text: "Ok".into(),
            objects: objects.collect(),
            skill: None,
        });
    }
    // The skill alone lifts this short chat over the limit for a summary.
    e.studio.view.preferences.percent = 40;
    let a = detached();
    let ctx = e.prepare_context("/noon Go", &a, false)?;
    assert_eq!(ctx.history.len(), 6);
    assert!(ctx.summary.is_none() && e.studio.view.summaries.is_empty());
    assert!(ctx.guide.is_some());
    // Whoever asks for a summary still hears that there is nothing to gain.
    e.studio.set_skill(Some("noon".into()));
    let error = e.prepare_context("", &a, true).err().ok_or("compacted")?;
    assert!(error.to_string().starts_with("No smaller safe summary."));
    Ok(())
}

#[test]
fn the_meter_follows_the_skill_of_the_chat() -> Test {
    let dir = tempfile::tempdir()?;
    let (mut e, _) = editor(dir.path())?;
    let none = usage(&mut e, "Go")?;
    e.skill_command(Command::Use(Some("dusk".into())));
    let with = usage(&mut e, "Go")?;
    assert!(with.skills > none.skills);
    assert!(with.schemas < none.schemas);
    // Typing its name counts the same, and an unfinished name is not an error.
    e.skill_command(Command::Use(None));
    assert_eq!(usage(&mut e, "/dusk Go")?, with);
    assert_eq!(usage(&mut e, "/dus Go")?.schemas, none.schemas);
    e.skill_command(Command::Use(Some("dusk".into())));
    e.skill_command(Command::Permit(
        "dusk".into(),
        rengine_skills::Tool::Delete,
        false,
    ));
    settle(&mut e)?;
    assert!(usage(&mut e, "Go")?.schemas < with.schemas);
    Ok(())
}

#[test]
fn the_review_names_the_skill_that_would_leave_the_computer() -> Test {
    let dir = tempfile::tempdir()?;
    let (mut e, sent) = editor(dir.path())?;
    e.studio.view.shared.clear();
    for (turkish, about, line) in [
        (true, "beceri metinleri", "\n\nBeceri: /dusk 1.0"),
        (false, "skill texts", "\n\nSkill: /dusk 1.0"),
    ] {
        e.studio.view.settings.user.turkish = turkish;
        ask(&mut e, "/dusk Go")?;
        let review = e.studio.view.review.as_ref().ok_or("no review")?;
        assert!(review.detail.contains(about) && review.detail.ends_with(line));
        e.dispatch(Request::Cancel)?;
        assert_eq!(e.studio.unsent.take().as_deref(), Some("/dusk Go"));
    }
    assert!(sent.try_recv().is_err() && e.studio.skills.active.is_none());

    // The approval counts for the skill on the screen and for no other.
    e.studio.set_skill(Some("dusk".into()));
    ask(&mut e, "Go")?;
    e.studio.skills.active = None;
    assert!(matches!(e.dispatch(Request::Accept), Err(Failure::Stale)));
    assert!(e.studio.job.is_none() && e.studio.view.shared.is_empty());
    ask(&mut e, "/dusk Go")?;
    e.dispatch(Request::Accept)?;
    assert!(e.studio.job.is_some());
    let skill = e.studio.view.chat[0].skill.as_ref().ok_or("no skill")?;
    assert_eq!(skill.name, "dusk");
    Ok(())
}

#[test]
fn a_reply_beyond_its_skill_changes_nothing() -> Test {
    let dir = tempfile::tempdir()?;
    let (mut e, sent) = editor(dir.path())?;
    let entity = e.selected.ok_or("no selection")?;
    let (before, base) = (e.project.clone(), e.project.revision());
    let reply = |ops: &[SceneOp]| {
        let batch = OpBatch {
            batch_id: Uuid::new_v4(),
            base_revision: base,
            ops: ops.to_vec(),
        };
        let answer = Answer {
            text: "Done.".into(),
            proposal: Some(Proposal::Scene(batch)),
        };
        Reply::Answer(base, Some(entity), answer)
    };
    let sun = SceneOp::SetLighting {
        lighting: Lighting {
            elevation_degrees: 8.,
            ..Lighting::default()
        },
    };
    let paint = SceneOp::SetMaterial {
        entity,
        color: [1., 0., 0.],
    };
    send(&mut e, &sent, "/dusk Go")?;
    let error = e.receive(reply(&[sun.clone(), paint.clone()])).err();
    let error = error.ok_or("it was accepted")?.to_string();
    assert_eq!(error, Problem::Tool.to_string());
    assert!(e.studio.pending.is_none() && e.project == before);

    // A permitted change is only a proposal, like without a skill.
    e.receive(reply(std::slice::from_ref(&sun)))?;
    assert!(matches!(e.studio.pending, Some(Pending::Apply(_))));
    assert!(e.project == before);
    e.dispatch(Request::Cancel)?;

    // The limit ends with the skill.
    e.skill_command(Command::Use(None));
    send(&mut e, &sent, "Go")?;
    e.receive(reply(&[sun, paint]))?;
    assert!(matches!(e.studio.pending, Some(Pending::Apply(_))));
    Ok(())
}

#[test]
fn skills_wait_while_a_request_is_open() -> Test {
    let dir = tempfile::tempdir()?;
    let (mut e, _) = editor(dir.path())?;
    ask(&mut e, "Go")?;
    e.poll_skills();
    let reason = "Finish or dismiss the current request before changing skills.";
    assert_eq!(e.files.view.skills.blocked, Some(reason));
    e.skill_command(Command::Remove("dusk".into()));
    assert_eq!(notice(&e), Some((reason, true)));
    // What the request was built from stays the same until it is over.
    e.refresh_skills();
    assert!(!e.studio.skills.busy());
    e.dispatch(Request::Cancel)?;
    e.poll_skills();
    assert!(e.files.view.skills.blocked.is_none());
    assert_eq!(e.files.view.skills.skills.len(), 1);
    Ok(())
}

/// Remove a field on every level, as if the file had been written by an older version.
fn strip(value: &mut serde_json::Value, field: &str) {
    match value {
        serde_json::Value::Object(map) => {
            map.remove(field);
            map.values_mut().for_each(|value| strip(value, field));
        }
        serde_json::Value::Array(list) => list.iter_mut().for_each(|value| strip(value, field)),
        _ => {}
    }
}

#[test]
fn the_skill_belongs_to_its_conversation_and_old_files_still_open() -> Test {
    let dir = tempfile::tempdir()?;
    let (mut e, sent) = editor(dir.path())?;
    send(&mut e, &sent, "/dusk Go")?;
    e.dispatch(Request::Conversation(None))?;
    assert!(e.studio.skills.active.is_none());
    send(&mut e, &sent, "Hello")?;
    e.dispatch(Request::Conversation(Some(0)))?;
    assert_eq!(e.studio.skills.active.as_deref(), Some("dusk"));

    let e = open(dir.path(), "one")?;
    assert_eq!(e.studio.skills.active.as_deref(), Some("dusk"));
    assert_eq!(e.files.view.skills.active.as_deref(), Some("dusk"));
    let skill = e.studio.view.chat[0].skill.as_ref().ok_or("no skill")?;
    assert_eq!(skill.version.as_deref(), Some("1.0"));
    // Another project starts without it.
    assert!(open(dir.path(), "two")?.studio.skills.active.is_none());

    let file = dir.path().join("chat/one.json");
    let mut saved = serde_json::from_slice(&fs::read(&file)?)?;
    strip(&mut saved, "skill");
    fs::write(&file, serde_json::to_vec(&saved)?)?;
    let e = open(dir.path(), "one")?;
    assert!(!e.studio.view.history_warning && e.studio.skills.active.is_none());
    assert_eq!(e.studio.view.chat.len(), 2);
    assert_eq!(e.studio.view.chat[0].text, "/dusk Go");
    assert!(e.studio.view.chat[0].skill.is_none());
    Ok(())
}
