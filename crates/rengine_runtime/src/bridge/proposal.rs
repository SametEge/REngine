//! Changes of a program wait here for the person.
//!
//! There is one preview at a time, for the built-in assistant and all programs together. The
//! scene shows what would change, and only the person decides about it.

use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

use rengine_core::{EntityUid, SceneOp};
use rengine_mcp::{
    Agent,
    tools::{
        Answer, Changes, Files, Plan, Refusal,
        answer::{Decision, Preview, State},
    },
};
use rengine_ui::{Notice, Request, connect::What};
use uuid::Uuid;

use super::{Done, Next};
use crate::EditorSession;

/// A preview has to be visible for this long before a click on Apply counts. Without it a
/// program could show one, or exchange it, right below the finger of the person.
pub(super) const LOOK: Duration = Duration::from_millis(700);
/// Decisions that a program can still ask for.
const DECIDED: usize = 32;
/// Changes that programs can take back one after the other.
const CHANGES: usize = 64;

/// The preview that is visible right now.
pub(super) struct Proposal {
    id: Uuid,
    pub agent: Agent,
    /// Purpose in the words of the program.
    pub title: String,
    /// One line for every change.
    pub lines: Vec<String>,
    /// Approval steps back in the history instead of adding to it.
    undo: bool,
    /// First frame that showed it.
    shown: Option<Instant>,
}

/// Outcome of an earlier preview.
pub(super) struct Decided {
    id: Uuid,
    agent: Agent,
    state: State,
}

/// An approved change of a program, with the revisions of the scene around it.
pub(super) struct Change {
    agent: Agent,
    before: u64,
    after: u64,
    lines: Vec<String>,
}

/// Wishes of a program and the edit that they lead to.
pub(super) struct Planned {
    changes: Changes,
    base: u64,
    plan: Result<Plan, Refusal>,
}

impl EditorSession {
    /// Translate wishes into an edit. A large scene takes a while, so that the thread of the
    /// program does it with a copy of the project.
    pub(super) fn plan_changes(&self, agent: Agent, changes: Changes) -> Result<Next, Refusal> {
        self.free_for(agent)?;
        let project = self.project.clone();
        let staged: BTreeMap<_, _> = self
            .bridge
            .staged
            .iter()
            .filter(|(_, file)| file.agent == agent)
            .map(|(&id, file)| (id, file.resource.clone()))
            .collect();
        let models = &self.studio.models;
        let sizes: BTreeMap<_, _> = models.iter().map(|(&id, m)| (id, m.size())).collect();
        Ok(Next::Work(Box::new(move |_| {
            let files = Files {
                staged: &staged,
                size: &|source| sizes.get(&source).copied(),
            };
            let plan = changes.plan(&project, &files);
            Done::Plan(Box::new(Planned {
                changes,
                base: project.revision(),
                plan,
            }))
        })))
    }

    /// Show the finished edit. A waiting preview of the same program makes room for it.
    pub(super) fn propose(&mut self, agent: Agent, planned: Planned) -> Result<Next, Refusal> {
        // The person was faster. The same wishes can still make sense.
        if self.project.revision() != planned.base {
            return self.plan_changes(agent, planned.changes);
        }
        let plan = planned.plan?;
        let selected = plan.created.last().map(|new| new.id);
        let selected = selected.or_else(|| plan.ops.iter().rev().find_map(touched));
        let mut lines = joining(&plan.ops);
        lines.extend(plan.lines);
        let title = planned.changes.title;
        let preview = self.stage_proposal(agent, title, plan.ops, selected, lines, false)?;
        Ok(Next::Answer(Answer::Preview(Preview {
            created: plan.created,
            ..preview
        })))
    }

    /// The last change of the program can be taken back while nothing newer exists. That is a
    /// change of the scene as well, so that the person decides about it, too.
    pub(super) fn propose_undo(&mut self, agent: Agent) -> Result<Next, Refusal> {
        let changes = &self.bridge.changes;
        if !changes.iter().any(|change| change.agent == agent) {
            return Err(Refusal::NothingToUndo);
        }
        let last = changes
            .last()
            .filter(|last| last.agent == agent && last.after == self.project.revision())
            .ok_or(Refusal::NotLast)?;
        let lines = last.lines.iter().map(|line| format!("Take back: {line}"));
        let lines = lines.collect();
        let ops = self.history.last().ok_or(Refusal::NotLast)?.to_vec();
        let selected = ops.iter().rev().find_map(touched);
        let preview = self.stage_proposal(agent, String::new(), ops, selected, lines, true)?;
        Ok(Next::Answer(Answer::Preview(preview)))
    }

    fn stage_proposal(
        &mut self,
        agent: Agent,
        title: String,
        ops: Vec<SceneOp>,
        selected: Option<EntityUid>,
        lines: Vec<String>,
        undo: bool,
    ) -> Result<Preview, Refusal> {
        self.free_for(agent)?;
        let heading = match lines.len() {
            _ if undo => "Take back the last change".to_owned(),
            1 => "One proposed change".into(),
            n => format!("{n} proposed changes"),
        };
        // An older preview only makes room for one that passed every check.
        let id = self
            .stage_external(ops, selected, heading, lines.join("\n"))
            .map_err(Refusal::Input)?;
        self.settle_proposal(State::Dismissed);
        self.bridge.proposal = Some(Proposal {
            id,
            agent,
            title,
            lines: lines.clone(),
            undo,
            shown: None,
        });
        self.message = None;
        self.call_person();
        Ok(Preview {
            preview: id,
            changes: lines,
            created: vec![],
        })
    }

    /// What the person decided. The editor answers at once and never waits.
    pub(super) fn decision(&self, agent: Agent, id: Uuid) -> Result<Next, Refusal> {
        let waiting = self.bridge.proposal.as_ref();
        let state = if waiting.is_some_and(|p| (p.id, p.agent) == (id, agent)) {
            State::Waiting
        } else {
            let mut decided = self.bridge.decided.iter();
            let known = decided.find(|d| (d.id, d.agent) == (id, agent));
            known.ok_or(Refusal::NoPreview)?.state
        };
        Ok(Next::Answer(Answer::Decision(Decision {
            preview: id,
            state,
            revision: self.project.revision(),
        })))
    }

    /// The program takes its own preview back.
    pub(super) fn withdraw(&mut self, agent: Agent, id: Uuid) -> Result<Next, Refusal> {
        let waiting = self.bridge.proposal.as_ref();
        if waiting.is_some_and(|p| (p.id, p.agent) == (id, agent)) {
            self.drop_proposal();
            self.log(agent, What::Discarded, 0, false);
            self.tell(agent, "Took the preview back. The scene is unchanged.");
        }
        self.decision(agent, id)
    }

    /// Remove the preview of a program from the window without a decision of the person.
    pub(super) fn drop_proposal(&mut self) {
        let shown = self.preview_batch();
        if shown.is_some() && shown == self.bridge.proposal.as_ref().map(|p| p.id) {
            self.take_preview();
        }
        self.settle_proposal(State::Dismissed);
    }

    /// The preview is over. Its program can ask how it ended.
    fn settle_proposal(&mut self, state: State) {
        if let Some(Proposal { id, agent, .. }) = self.bridge.proposal.take() {
            let decided = &mut self.bridge.decided;
            decided.push_back(Decided { id, agent, state });
            if decided.len() > DECIDED {
                decided.pop_front();
            }
        }
    }

    /// Something else in the editor can end the preview as well.
    pub(super) fn follow_proposal(&mut self) -> bool {
        let shown = self.preview_batch();
        let waiting = self.bridge.proposal.as_ref();
        let gone = waiting.is_some_and(|proposal| shown != Some(proposal.id));
        if gone {
            self.settle_proposal(State::Dismissed);
        }
        gone
    }

    /// The person can see the preview from this frame on.
    pub(crate) fn proposal_drawn(&mut self) {
        if let Some(proposal) = &mut self.bridge.proposal {
            proposal.shown.get_or_insert_with(Instant::now);
        }
    }

    fn tell(&mut self, agent: Agent, text: &str) {
        self.message = Some(Notice::info(format!("{} · {text}", agent.label())));
    }

    /// Carry out the decision of the person about the preview of a program. `false` means that
    /// the request belongs to the built-in assistant.
    pub(crate) fn decide_external(&mut self, request: &Request) -> bool {
        let Some(proposal) = &self.bridge.proposal else {
            return false;
        };
        if self.preview_batch() != Some(proposal.id) {
            return false;
        }
        let agent = proposal.agent;
        match request {
            Request::Accept => {
                let look = self.bridge.look;
                if proposal.shown.is_none_or(|shown| shown.elapsed() < look) {
                    self.tell(
                        agent,
                        "This preview has just arrived. Look at it, then choose Apply again.",
                    );
                    return true;
                }
                self.approve(agent);
            }
            Request::Cancel => {
                self.drop_proposal();
                self.log(agent, What::Discarded, 0, false);
                self.tell(agent, "Dismissed. No changes applied to the scene.");
            }
            _ => return false,
        }
        self.show_programs();
        true
    }

    fn approve(&mut self, agent: Agent) {
        let Some((batch, selected)) = self.take_preview() else {
            return;
        };
        let (undo, lines) = self
            .bridge
            .proposal
            .as_mut()
            .map(|p| (p.undo, std::mem::take(&mut p.lines)))
            .unwrap_or_default();
        let what = if undo { What::Undone } else { What::Applied };
        let before = self.project.revision();
        if let Err(error) = self.apply_external(batch, selected, undo) {
            self.settle_proposal(State::Dismissed);
            self.log(agent, what, lines.len(), true);
            self.prune_models();
            let text = format!("{} · {error}", agent.label());
            self.message = Some(Notice::error(text));
            return;
        }
        self.settle_proposal(State::Applied);
        self.log(agent, what, lines.len(), false);
        let after = self.project.revision();
        let changes = &mut self.bridge.changes;
        if undo {
            // The scene is again as it was after the change before this one.
            let undone = changes.pop();
            if let (Some(undone), Some(last)) = (undone, changes.last_mut())
                && last.after == undone.before
            {
                last.after = after;
            }
            self.tell(agent, "Edit undone.");
        } else {
            self.tell(
                agent,
                &match lines.len() {
                    1 => "Applied one edit. Undo with Ctrl+Z.".to_owned(),
                    n => format!("Applied {n} edits together. Undo with Ctrl+Z."),
                },
            );
            let changes = &mut self.bridge.changes;
            changes.push(Change {
                agent,
                before,
                after,
                lines,
            });
            if changes.len() > CHANGES {
                changes.remove(0);
            }
        }
        self.join_staged();
        self.prune_models();
    }
}

/// Object that an operation leaves in the scene.
fn touched(op: &SceneOp) -> Option<EntityUid> {
    match op {
        SceneOp::SpawnEntity { entity, .. }
        | SceneOp::Replace { entity, .. }
        | SceneOp::UpdateTransform { entity, .. }
        | SceneOp::SetMaterial { entity, .. }
        | SceneOp::SetPickup { entity, .. } => Some(*entity),
        _ => None,
    }
}

/// Files that join the project together with the change.
fn joining(ops: &[SceneOp]) -> Vec<String> {
    let name = |op: &SceneOp| match op {
        SceneOp::Resource {
            value: Some(file), ..
        } => Some(format!("Add file {} to the project", file.name)),
        _ => None,
    };
    ops.iter().filter_map(name).collect()
}
