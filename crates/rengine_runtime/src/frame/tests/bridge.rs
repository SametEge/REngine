//! A change of an external program in the real window pass, decided with the mouse.
use rengine_mcp::{
    Agent, Permissions,
    link::{Reply, Request},
    tools::{
        Answer, Call,
        answer::{Decision, Preview, State},
    },
};
use serde_json::{Value, json};

use super::*;
use crate::bridge::tests::{Desk, Far, look, reach, tower};

/// Ask like a program, while the window goes on drawing.
fn ask(a: &mut App, root: &Path, tool: &str, arguments: Value) -> Test<Answer> {
    let (root, project) = (root.to_owned(), a.e.files.id);
    let call = Call::parse(tool, Some(arguments))?;
    let work = std::thread::spawn(move || -> Far<Reply> {
        let link = reach(&root, Agent::Codex, project)?;
        Ok(link.ask(&Request::Tool(call))?)
    });
    while !work.is_finished() {
        a.events(vec![]);
    }
    let reply = work.join().map_err(|_| "the program panicked")?;
    match reply.map_err(|error| -> Box<dyn std::error::Error> { error })? {
        Reply::Done(answer) => Ok(answer),
        other => Err(format!("no answer: {other:?}").into()),
    }
}

fn propose(a: &mut App, root: &Path, name: &str) -> Test<Preview> {
    match ask(a, root, "preview_changes", tower(name))? {
        Answer::Preview(preview) => Ok(preview),
        other => Err(format!("no preview: {other:?}").into()),
    }
}

fn decided(a: &mut App, root: &Path, preview: &Preview) -> Test<State> {
    let wish = json!({"preview": preview.preview});
    match ask(a, root, "apply_preview", wish)? {
        Answer::Decision(Decision { state, .. }) => Ok(state),
        other => Err(format!("no decision: {other:?}").into()),
    }
}

#[test]
fn a_person_decides_with_the_mouse_about_the_change_of_a_program() -> Test {
    let mut desk = Desk::new()?;
    desk.allow(Agent::Codex, Permissions::reviewed())?;
    let root = desk.root();
    // The folder has to outlive the editor, which writes into it until the end.
    let Desk { e, home, .. } = desk;
    let mut a = App::new()?;
    a.e = e;
    a.settle();
    let before = a.e.project.clone();
    let objects = before.entities().len();
    let shapes = a.draws.len();

    look(&mut a.e, Duration::from_secs(3600));
    let preview = propose(&mut a, &root, "Kule")?;
    a.settle();
    // The window shows the change, the program behind it and its words as a quote.
    assert_eq!(a.draws.len(), shapes + 1);
    a.locate("Codex")?;
    assert!(
        a.labels.iter().any(|(text, _)| text.contains("“Kule dik”")),
        "{:?}",
        a.labels
    );
    // A click that comes too early only explains itself.
    let apply = a.locate("Uygula")?;
    a.click(apply);
    assert_eq!(a.e.project, before);
    assert_eq!(decided(&mut a, &root, &preview)?, State::Waiting);
    let hint = a.e.message.as_ref().ok_or("no hint")?;
    assert!(
        hint.text
            .starts_with("Codex · This preview has just arrived")
    );
    look(&mut a.e, Duration::ZERO);
    a.click(apply);
    assert_eq!(a.e.project.entities().len(), objects + 1);
    assert_eq!(decided(&mut a, &root, &preview)?, State::Applied);
    assert!(a.locate("Uygula").is_err());

    let applied = a.e.project.clone();
    let preview = propose(&mut a, &root, "Çit")?;
    a.settle();
    assert_eq!(a.draws.len(), shapes + 2);
    a.click(a.locate("Vazgeç")?);
    assert_eq!(a.e.project, applied);
    assert_eq!(a.draws.len(), shapes + 1);
    assert_eq!(decided(&mut a, &root, &preview)?, State::Dismissed);

    a.e.action(Action::Undo)?;
    assert!(a.e.project.same_content(&before));
    drop(a);
    drop(home);
    Ok(())
}
