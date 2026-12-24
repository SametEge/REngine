//! One person's copy of the project. It keeps what the room confirmed apart from edits that
//! still wait for an answer, so an interruption loses nothing and shows nothing wrong.

use std::collections::VecDeque;

use rengine_core::ProjectSnapshot;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    change::{Change, Edit, Refusal, apply, digest},
    message::{Event, MAX_OBJECTS, Resume},
};

/// Edits that can wait for a connection.
pub const MAX_WAITING: usize = 512;

/// Copy of a shared project. Saving it keeps unsent edits across a restart.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Replica {
    /// Own identity in the room, nil before the first visit.
    pub me: Uuid,
    epoch: Uuid,
    seq: u64,
    confirmed: ProjectSnapshot,
    /// The content is a real project and not just the empty start of a first visit.
    filled: bool,
    waiting: VecDeque<Edit>,
    #[serde(skip)]
    live: bool,
}

/// What a message from the room means for the editor.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// Nothing to draw.
    Nothing,
    /// The visible project changed. The changes come from someone else.
    Changed {
        /// Author.
        by: Uuid,
        /// Applied changes from the previous state.
        changes: Vec<Change>,
    },
    /// The whole visible project may have changed.
    Rebuilt,
    /// Everything arrived. Send these edits again, in this order.
    Live(Vec<Edit>),
    /// One of the own edits was not applied and is no longer visible.
    Refused {
        /// Edit as it was made.
        edit: Edit,
        /// Reason.
        why: Refusal,
    },
    /// This copy cannot follow the room. Connect again to get a new one.
    Broken,
}

impl Replica {
    /// Start from the project that opened the room.
    pub fn new(project: ProjectSnapshot) -> Self {
        Self {
            confirmed: project,
            filled: true,
            ..Self::empty()
        }
    }

    /// Start without knowing the project yet.
    pub fn empty() -> Self {
        Self {
            me: Uuid::nil(),
            epoch: Uuid::nil(),
            seq: 0,
            confirmed: ProjectSnapshot::default(),
            filled: false,
            waiting: VecDeque::new(),
            live: false,
        }
    }

    /// Position for the next hello. None before the first visit.
    pub fn resume(&self) -> Option<Resume> {
        (!self.me.is_nil()).then(|| Resume {
            epoch: self.epoch,
            seq: self.seq,
            waiting: self.waiting.iter().map(|e| e.id).collect(),
        })
    }

    /// The copy contains a project, maybe not the newest one.
    pub fn filled(&self) -> bool {
        self.filled
    }

    /// The room answers edits right now.
    pub fn live(&self) -> bool {
        self.live
    }

    /// The connection ended. Edits wait from here on.
    pub fn lost(&mut self) {
        self.live = false;
    }

    /// Edits without an answer.
    pub fn waiting(&self) -> usize {
        self.waiting.len()
    }

    /// Too many edits wait for a connection.
    pub fn full(&self) -> bool {
        self.waiting.len() >= MAX_WAITING
    }

    /// Project as the room confirmed it.
    pub fn confirmed(&self) -> &ProjectSnapshot {
        &self.confirmed
    }

    /// Remember an edit until the room answers. Returns it when it can be sent now.
    pub fn record(&mut self, edit: Edit) -> Option<Edit> {
        self.waiting.push_back(edit.clone());
        self.live.then_some(edit)
    }

    /// Give up all edits without an answer, and return them in their order.
    pub fn abandon(&mut self) -> Vec<Edit> {
        std::mem::take(&mut self.waiting).into()
    }

    /// The confirmed project with every waiting edit that still fits. The room will refuse
    /// the others, so showing them would only make them jump back later.
    pub fn view(&self) -> ProjectSnapshot {
        let mut project = self.confirmed.clone();
        for edit in &self.waiting {
            let _ = apply(&mut project, &edit.changes);
        }
        project
    }

    fn broken(&mut self) -> Step {
        self.live = false;
        self.epoch = Uuid::nil();
        self.seq = 0;
        Step::Broken
    }

    /// Follow the room. Messages without a meaning for the project return [`Step::Nothing`].
    pub fn take(&mut self, event: &Event) -> Step {
        match event {
            Event::Welcome(welcome) => {
                self.me = welcome.you;
                self.live = false;
                if self.epoch != welcome.epoch {
                    // Only a snapshot can follow, because no commit fits this position.
                    self.epoch = welcome.epoch;
                    self.seq = u64::MAX;
                }
                Step::Nothing
            }
            Event::Snapshot {
                seq,
                project,
                settled,
            } => {
                if !fits(project) {
                    return self.broken();
                }
                self.seq = *seq;
                self.confirmed = (**project).clone();
                self.filled = true;
                self.waiting.retain(|e| !settled.contains(&e.id));
                Step::Rebuilt
            }
            Event::Commit(commit) => {
                if self.seq.checked_add(1) != Some(commit.seq) {
                    return self.broken();
                }
                let Ok(changes) = apply(&mut self.confirmed, &commit.edit.changes) else {
                    return self.broken();
                };
                if !fits(&self.confirmed) {
                    return self.broken();
                }
                self.seq = commit.seq;
                let own = commit.author == self.me;
                let place = self
                    .waiting
                    .iter()
                    .position(|e| own && e.id == commit.edit.id);
                if let Some(place) = place {
                    let edit = self.waiting.remove(place);
                    if place == 0 && edit.is_some_and(|e| e.changes == commit.edit.changes) {
                        // It was already visible.
                        return Step::Nothing;
                    }
                }
                Step::Changed {
                    by: commit.author,
                    changes,
                }
            }
            Event::Live { seq, digest: sum } => {
                if *seq != self.seq || *sum != digest(&self.confirmed) {
                    return self.broken();
                }
                self.live = true;
                Step::Live(self.waiting.iter().cloned().collect())
            }
            Event::Refused { id, why } => {
                let place = self.waiting.iter().position(|e| e.id == *id);
                match place.and_then(|n| self.waiting.remove(n)) {
                    Some(edit) => Step::Refused {
                        edit,
                        why: why.clone(),
                    },
                    None => Step::Nothing,
                }
            }
            _ => Step::Nothing,
        }
    }
}

/// A room never has more objects. Something that sends more only looks like a room.
fn fits(project: &ProjectSnapshot) -> bool {
    let scenes = project
        .scene_names()
        .filter_map(|name| project.objects_in(name));
    scenes.map(|objects| objects.len()).sum::<usize>() <= MAX_OBJECTS
}
