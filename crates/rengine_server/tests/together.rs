//! Several people work on one project at the same time.

mod support;

use rengine_collab::{message::Role, seat::News};
use rengine_core::{EntityUid, SceneOp};
use support::{Outcome, Party, agree, cube, sample, wait};

#[test]
fn edits_of_everyone_reach_everyone() -> Outcome {
    let (project, ids) = sample(3)?;
    let mut party = Party::open(&project)?;
    let mut owner = party.owner()?;
    let mut deniz = party.friend(&mut owner, Role::Editor, "Deniz")?;
    let mut ece = party.friend(&mut owner, Role::Editor, "Ece")?;
    assert_eq!(deniz.project.entities().len(), 3);
    // Three people edit three objects without waiting for each other.
    owner.paint(ids[0], [1., 0., 0.])?;
    deniz.shift(ids[1], 9.)?;
    let new = EntityUid::generate();
    let data = cube("Tower", 4.);
    ece.edit(SceneOp::SpawnEntity { entity: new, data })?;
    agree(&mut [&mut owner, &mut deniz, &mut ece])?;
    for person in [&owner, &deniz, &ece] {
        assert_eq!(person.object(ids[0])?.color, [1., 0., 0.]);
        assert_eq!(person.object(ids[1])?.transform.translation[0], 9.);
        assert_eq!(person.object(new)?.name, "Tower");
    }
    let by = owner.person("Ece")?.id;
    let seen = |n: &News| matches!(n, News::Changed { by: who, .. } if *who == by);
    assert!(owner.news.iter().any(seen));
    // A person who leaves stays on the list and is no longer present.
    drop(ece);
    wait("Ece to leave", &mut [&mut owner, &mut deniz], |people| {
        people
            .iter()
            .all(|p| p.person("Ece").is_ok_and(|e| !e.online))
    })?;
    Ok(())
}
