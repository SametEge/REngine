//! Previews of external programs.
//!
//! They share the review bar and the scene preview with the assistant, so that a person decides
//! about every change in the same way. They never enter its conversation, because that text is
//! sent to the AI account of the person.

use super::*;

impl EditorSession {
    /// Identity of the preview in the review bar, whoever proposed it.
    pub(crate) fn preview_batch(&self) -> Option<Uuid> {
        match &self.studio.pending {
            Some(Pending::Apply(preview)) => Some(preview.batch.batch_id),
            _ => None,
        }
    }

    /// Show an edit in place of the present preview. After an error nothing has changed.
    pub(crate) fn stage_external(
        &mut self,
        ops: Vec<SceneOp>,
        selected: Option<EntityUid>,
        title: String,
        detail: String,
    ) -> std::result::Result<Uuid, String> {
        crate::history::check_edits(&self.project, &ops).map_err(|e| e.to_string())?;
        let mut project = self.project.clone();
        // A moved group needs more operations than a batch of the assistant may have.
        project.edit(&ops).map_err(|e| e.to_string())?;
        if project.entities().len() > 4096 {
            return Err(ModelError::Limit.to_string());
        }
        if project.same_content(&self.project) {
            return Err("The scene already looks like this. Nothing would change.".into());
        }
        let batch = OpBatch {
            batch_id: Uuid::new_v4(),
            base_revision: self.project.revision(),
            ops,
        };
        let id = batch.batch_id;
        // A sentence that the person is still writing has nothing to do with this decision.
        self.local_review = false;
        self.studio.view.review = Some(Review {
            title,
            detail,
            confirm: "Apply",
            preview: true,
        });
        self.studio.pending = Some(Pending::Apply(Box::new(Preview {
            selected: selected.filter(|id| project.entities().contains_key(id)),
            project,
            batch,
            camera: self.camera.clone(),
            character: None,
        })));
        Ok(id)
    }

    /// Take the preview out of the window. The scene is as it was before.
    pub(crate) fn take_preview(&mut self) -> Option<(OpBatch, Option<EntityUid>)> {
        self.preview_batch()?;
        self.studio.view.review = None;
        match self.studio.pending.take() {
            Some(Pending::Apply(preview)) => Some((preview.batch, preview.selected)),
            _ => None,
        }
    }

    /// Carry out an approved edit. `undo` steps back in the history instead, because the edit is
    /// its latest entry.
    pub(crate) fn apply_external(
        &mut self,
        batch: OpBatch,
        selected: Option<EntityUid>,
        undo: bool,
    ) -> std::result::Result<(), SceneError> {
        if !undo && let Some(result) = self.apply_in_room(batch.batch_id, selected) {
            return result;
        }
        if batch.base_revision != self.project.revision() {
            return Err(SceneError::Conflict);
        }
        if undo {
            // The person agreed to take back this very step. With another history, or an empty
            // one, a step would do something else or nothing at all.
            if self.history.last() != Some(batch.ops.as_slice()) {
                return Err(SceneError::Conflict);
            }
            self.history
                .step(&mut self.project, &mut self.selected, false)?;
        } else {
            self.history
                .commit(&mut self.project, self.selected, batch.ops)?;
            self.selected = selected.filter(|id| self.project.entities().contains_key(id));
        }
        self.files.view.extra.clear();
        Ok(())
    }
}
