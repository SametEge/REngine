//! Proposals while other people edit the same project.

use rengine_core::ProjectSnapshot;
use uuid::Uuid;

use super::{Pending, Studio};
use crate::{history::check_edits, interaction::Camera};

/// Why a proposal ends without a decision.
pub(crate) const GONE: &str =
    "Others changed the same objects, so this proposal no longer fits. Ask again.";

impl Studio {
    /// Identity and result of the visible proposal.
    pub(crate) fn proposal(&self) -> Option<(Uuid, &ProjectSnapshot)> {
        match &self.pending {
            Some(Pending::Apply(preview)) => Some((preview.batch.batch_id, &preview.project)),
            _ => None,
        }
    }

    /// Show the visible proposal on top of newer work.
    pub(crate) fn renew_proposal(&mut self, project: ProjectSnapshot) {
        if let Some(Pending::Apply(preview)) = &mut self.pending {
            preview.selected = preview
                .selected
                .filter(|id| project.entities().contains_key(id));
            preview.project = project;
        }
    }

    /// Continue with the visible proposal in a project that no longer belongs to a room.
    /// Returns whether it fits there.
    pub(crate) fn keep_proposal(&mut self, project: &ProjectSnapshot) -> bool {
        let Some(Pending::Apply(preview)) = &mut self.pending else {
            return true;
        };
        preview.batch.base_revision = project.revision();
        let mut next = project.clone();
        let fits = check_edits(project, &preview.batch.ops).is_ok();
        if fits && next.apply(&preview.batch).is_ok() {
            preview.project = next;
            return true;
        }
        false
    }

    /// Give up a proposal that no longer fits. Returns the camera from before it.
    pub(crate) fn drop_proposal(&mut self) -> Option<Camera> {
        if !matches!(self.pending, Some(Pending::Apply(_))) {
            return None;
        }
        let Some(Pending::Apply(preview)) = self.pending.take() else {
            return None;
        };
        self.view.review = None;
        self.view.message = GONE.into();
        self.view.error = true;
        self.record_tool("Dismissed", GONE, Vec::new());
        Some(preview.camera)
    }
}
