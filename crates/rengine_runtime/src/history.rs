//! Compact, bounded undo entries. Replays always advance the project revision.
use std::collections::VecDeque;

use rengine_core::{EntityUid, OpBatch, ProjectSnapshot, SceneError, SceneOp, Shape};

#[derive(Default)]
pub(super) struct History {
    undo: VecDeque<Entry>,
    redo: VecDeque<Entry>,
}

struct Entry {
    ops: Vec<SceneOp>,
    selection: Option<EntityUid>,
}

pub(super) fn check_edits(project: &ProjectSnapshot, ops: &[SceneOp]) -> Result<(), SceneError> {
    for op in ops {
        let id = match op {
            SceneOp::Replace { entity, .. }
            | SceneOp::SetMaterial { entity, .. }
            | SceneOp::SetPickup { entity, .. }
            | SceneOp::UpdateTransform { entity, .. }
            | SceneOp::DeleteEntity { entity } => entity,
            _ => continue,
        };
        if let Some(old) = project.entities().get(id)
            && old.components.locked
        {
            let mut unlocked = old.clone();
            unlocked.components.locked = false;
            if !matches!(op,SceneOp::Replace{data,..} if data==&unlocked) {
                return Err(SceneError::Locked);
            }
        }
    }
    Ok(())
}
impl History {
    pub fn retains_source(&self, asset: EntityUid) -> bool {
        self.undo
            .iter()
            .chain(&self.redo)
            .flat_map(|e| &e.ops)
            .any(|op| matches!(op,SceneOp::Resource{value:Some(r),..} if r.source==asset))
    }

    /// Operations of the next undo step.
    pub fn last(&self) -> Option<&[SceneOp]> {
        self.undo.back().map(|entry| entry.ops.as_slice())
    }

    pub fn available(&self) -> [bool; 2] {
        [!self.undo.is_empty(), !self.redo.is_empty()]
    }

    pub fn references(&self, asset: EntityUid) -> bool {
        self.undo.iter().chain(&self.redo).flat_map(|e| &e.ops).any(
            |op| matches!(op, SceneOp::SpawnEntity {data, ..} | SceneOp::Replace{data,..} if data.shape==Shape::Mesh(asset)),
        )
    }

    pub fn commit(
        &mut self,
        project: &mut ProjectSnapshot,
        selection: Option<EntityUid>,
        ops: Vec<SceneOp>,
    ) -> Result<(), SceneError> {
        check_edits(project, &ops)?;
        let inverse = project.edit(&ops)?;
        self.push(inverse, selection);
        Ok(())
    }

    pub fn record(
        &mut self,
        project: &mut ProjectSnapshot,
        selection: Option<EntityUid>,
        batch: &OpBatch,
    ) -> Result<(), SceneError> {
        check_edits(project, &batch.ops)?;
        let inverse = project.apply_recorded(batch)?;
        self.push(inverse, selection);
        Ok(())
    }

    fn push(&mut self, ops: Vec<SceneOp>, selection: Option<EntityUid>) {
        if ops.is_empty() {
            return;
        }
        self.redo.clear();
        if self.undo.len() >= 128 {
            self.undo.pop_front();
        }
        self.undo.push_back(Entry { ops, selection });
    }

    pub fn step(
        &mut self,
        project: &mut ProjectSnapshot,
        selection: &mut Option<EntityUid>,
        redo: bool,
    ) -> Result<(), SceneError> {
        let (from, to) = if redo {
            (&mut self.redo, &mut self.undo)
        } else {
            (&mut self.undo, &mut self.redo)
        };
        let Some(entry) = from.back() else {
            return Ok(());
        };
        let ops = project.edit(&entry.ops)?;
        to.push_back(Entry {
            ops,
            selection: *selection,
        });
        *selection = entry
            .selection
            .filter(|id| project.entities().contains_key(id));
        from.pop_back();
        Ok(())
    }
}
