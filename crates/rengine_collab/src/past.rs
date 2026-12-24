//! Undo for one person. A step backwards is a new edit like any other. It only takes back
//! what is still there from the own edit, and leaves newer work of others alone.

use std::collections::VecDeque;

use rengine_core::{EntityUid, ProjectSnapshot, Shape};
use uuid::Uuid;

use crate::change::{Change, Clash, Conflict, Edit, Policy, resolve, write};

/// Steps that can be undone, as in a local project.
const DEPTH: usize = 128;
/// Refusals of one step before it is given up. It would only block the older ones.
const PATIENCE: u8 = 2;

struct Entry {
    /// Edit that brought the project here.
    edit: Uuid,
    changes: Vec<Change>,
    /// Place of the first edit in the own work. Undo and redo keep it.
    made: u64,
    /// Entry this one reverses, until the room accepts the step. It returns after a refusal.
    origin: Option<Box<Entry>>,
    refused: u8,
}

impl Entry {
    /// The room refused an edit, so nothing can lead back to it.
    fn cut(&mut self, edit: Uuid) {
        match &mut self.origin {
            Some(origin) if origin.edit == edit => self.origin = None,
            Some(origin) => origin.cut(edit),
            None => {}
        }
    }
    /// The room accepted an edit, so the entry it reverses never returns.
    fn settle(&mut self, edit: Uuid) {
        if self.edit == edit {
            self.origin = None;
        } else if let Some(origin) = &mut self.origin {
            origin.settle(edit);
        }
    }
    fn references(&self, id: EntityUid) -> bool {
        let own = self.changes.iter().any(|change| match change {
            Change::Object { before, after, .. } => [before, after]
                .into_iter()
                .flatten()
                .any(|d| d.shape == Shape::Mesh(id)),
            Change::Resource { before, after, .. } => [before, after]
                .into_iter()
                .flatten()
                .any(|r| r.source == id),
            _ => false,
        });
        own || self.origin.as_ref().is_some_and(|o| o.references(id))
    }
}

/// Own edits of this visit, oldest first.
#[derive(Default)]
pub struct Past {
    undo: VecDeque<Entry>,
    redo: VecDeque<Entry>,
    /// Steps that can no longer be repeated, but that the room can still refuse.
    unsure: Vec<Entry>,
    count: u64,
}

/// Result of a step through the own history.
#[derive(Debug, PartialEq)]
pub struct Stepped {
    /// Edit for the room. None when others replaced everything it would change.
    pub edit: Option<Edit>,
    /// Newer work of others that stays as it is.
    pub kept: Vec<Conflict>,
}

impl Past {
    /// Availability of undo and redo.
    pub fn available(&self) -> [bool; 2] {
        [!self.undo.is_empty(), !self.redo.is_empty()]
    }

    fn list(&mut self, redo: bool) -> &mut VecDeque<Entry> {
        if redo { &mut self.redo } else { &mut self.undo }
    }

    /// The next step is always at the end: the newest work to undo, or the oldest to repeat.
    /// The room can answer in another order than the one the steps were made in.
    fn insert(&mut self, entry: Entry, redo: bool) {
        let made = entry.made;
        let list = self.list(redo);
        let place = list.partition_point(|e| if redo { e.made > made } else { e.made < made });
        list.insert(place, entry);
    }

    /// Remember an own edit.
    pub fn record(&mut self, edit: &Edit) {
        let open = self.redo.drain(..).filter(|entry| entry.origin.is_some());
        self.unsure.extend(open);
        if self.undo.len() >= DEPTH {
            self.undo.pop_front();
        }
        self.count += 1;
        self.undo.push_back(Entry {
            edit: edit.id,
            changes: edit.changes.clone(),
            made: self.count,
            origin: None,
            refused: 0,
        });
    }

    /// Changes that the next step would make if nobody else had touched them.
    pub fn next(&self, redo: bool) -> Option<&[Change]> {
        let list = if redo { &self.redo } else { &self.undo };
        list.back().map(|entry| entry.changes.as_slice())
    }

    /// Take back the last own edit, or repeat the last one that was taken back. The project
    /// already shows the result. None when there is nothing left.
    pub fn step(&mut self, project: &mut ProjectSnapshot, redo: bool) -> Option<Stepped> {
        let entry = self.list(redo).pop_back()?;
        let back: Vec<_> = entry.changes.iter().cloned().map(Change::inverse).collect();
        let resolved = resolve(project, &back, Policy::Yield)
            .ok()
            .filter(|resolved| write(project, &resolved.changes).is_ok());
        let Some(resolved) = resolved else {
            // For example, a new file of someone else has the same name now.
            let kept = back.iter().map(|change| Conflict {
                target: change.target(),
                clash: Clash::InUse,
                by: None,
            });
            let kept = kept.collect();
            return Some(Stepped { edit: None, kept });
        };
        let kept = resolved.conflicts;
        if resolved.changes.is_empty() {
            return Some(Stepped { edit: None, kept });
        }
        let edit = Edit::new(resolved.changes);
        let next = Entry {
            edit: edit.id,
            changes: edit.changes.clone(),
            made: entry.made,
            origin: Some(Box::new(entry)),
            refused: 0,
        };
        self.insert(next, !redo);
        Some(Stepped {
            edit: Some(edit),
            kept,
        })
    }

    /// The room accepted an own edit.
    pub fn accepted(&mut self, edit: Uuid) {
        self.unsure.retain(|entry| entry.edit != edit);
        let entries = self.undo.iter_mut().chain(&mut self.redo);
        for entry in entries.chain(&mut self.unsure) {
            entry.settle(edit);
        }
    }

    /// The room did not accept an edit, so it cannot be undone either. A refused step
    /// returns, because it may be possible again in a moment.
    pub fn refused(&mut self, edit: Uuid) {
        let entries = self.undo.iter_mut().chain(&mut self.redo);
        for entry in entries.chain(&mut self.unsure) {
            entry.cut(edit);
        }
        let mut found = None;
        for redo in [false, true] {
            let list = self.list(redo);
            if let Some(place) = list.iter().position(|entry| entry.edit == edit) {
                found = list.remove(place).map(|entry| (entry, redo));
                break;
            }
        }
        if found.is_none() {
            let place = self.unsure.iter().position(|entry| entry.edit == edit);
            // Only steps backwards wait here.
            found = place.map(|place| (self.unsure.swap_remove(place), true));
        }
        if let Some((entry, redo)) = found
            && let Some(mut origin) = entry.origin
        {
            origin.refused += 1;
            if origin.refused < PATIENCE {
                self.insert(*origin, !redo);
            }
        }
    }

    /// A step backwards could need this file or model again.
    pub fn references(&self, id: EntityUid) -> bool {
        let entries = self.undo.iter().chain(&self.redo).chain(&self.unsure);
        entries.into_iter().any(|entry| entry.references(id))
    }

    /// Forget everything, for example after the whole project was replaced.
    pub fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
        self.unsure.clear();
    }
}
