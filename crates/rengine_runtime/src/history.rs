//! Compact, bounded undo entries. Replays always advance the project revision.
use std::collections::VecDeque;

use rengine_core::{EntityUid, OpBatch, ProjectSnapshot, SceneError, SceneOp, Shape};
use uuid::Uuid;

#[derive(Default)]
pub(super) struct History {
    undo: VecDeque<Entry>,
    redo: VecDeque<Entry>,
}

struct Entry {
    ops: Vec<SceneOp>,
    selection: Option<EntityUid>,
}

impl History {
    pub fn available(&self) -> [bool; 2] {
        [!self.undo.is_empty(), !self.redo.is_empty()]
    }

    pub fn references(&self, asset: EntityUid) -> bool {
        self.undo.iter().chain(&self.redo).flat_map(|e| &e.ops).any(
            |op| matches!(op, SceneOp::SpawnEntity {data, ..} if data.shape==Shape::Mesh(asset)),
        )
    }

    pub fn commit(
        &mut self,
        project: &mut ProjectSnapshot,
        selection: Option<EntityUid>,
        ops: Vec<SceneOp>,
    ) -> Result<(), SceneError> {
        let batch = OpBatch {
            batch_id: Uuid::new_v4(),
            base_revision: project.revision(),
            ops,
        };
        self.record(project, selection, &batch)
    }

    pub fn record(
        &mut self,
        project: &mut ProjectSnapshot,
        selection: Option<EntityUid>,
        batch: &OpBatch,
    ) -> Result<(), SceneError> {
        let ops = project.apply_recorded(batch)?;
        if !ops.is_empty() {
            self.redo.clear();
            if self.undo.len() >= 128 {
                self.undo.pop_front();
            }
            self.undo.push_back(Entry { ops, selection });
        }
        Ok(())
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
        let ops = project.apply_recorded(&OpBatch {
            batch_id: Uuid::new_v4(),
            base_revision: project.revision(),
            ops: entry.ops.clone(),
        })?;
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
