//! Non-blocking room boundary. Durable edits and ephemeral presence travel independently.

use std::sync::Arc;

use crossbeam_queue::ArrayQueue;
pub use rengine_core::PROTOCOL_VERSION;
use rengine_core::{EntityUid, OpBatch};
use serde::{Deserialize, Serialize};
use thiserror::Error;
use tokio::sync::mpsc;
use uuid::Uuid;

/// Axis-aligned preview of an AI job, without its prompt or provider details.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkRegion {
    /// Minimum XYZ corner in world space.
    pub min: [f32; 3],
    /// Maximum XYZ corner in world space.
    pub max: [f32; 3],
}

/// Latest participant pose. Decode and validate on the transport worker.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PresencePacket {
    /// Room-issued session identifier.
    pub participant: Uuid,
    /// Strictly increasing per session.
    pub sequence: u64,
    /// Camera origin in meters.
    pub camera_position: [f32; 3],
    /// Unit XYZW camera quaternion.
    pub camera_rotation: [f32; 4],
    /// World hit, absent when the pointer is outside the scene.
    pub cursor: Option<[f32; 3]>,
    /// Current selection. This is not a lease.
    pub selected: Option<EntityUid>,
    /// Optional area preview, independent of the scene history.
    pub ai_region: Option<WorkRegion>,
}

/// Recoverable backpressure. Ownership returns to the caller on failure.
#[derive(Debug, Error)]
pub enum SubmitError {
    /// Keep this edit pending until the worker has capacity.
    #[error("room queue full")]
    Full(OpBatch),
    /// Retain the edit for reconciliation after reconnecting.
    #[error("room worker disconnected")]
    Closed(OpBatch),
}

/// Editor-facing port to an asynchronous room worker.
pub trait CollabTransport: Send + Sync {
    /// Enqueue an edit immediately. Only a server commit acknowledges it.
    fn try_submit(&self, batch: OpBatch) -> Result<(), SubmitError>;

    /// Replace the pending pose without waiting for a network round trip.
    fn publish_presence(&self, packet: PresencePacket);
}

/// Bounded edit queue and a single replaceable presence slot.
pub struct RoomOutbox {
    edits: mpsc::Sender<OpBatch>,
    presence: Arc<ArrayQueue<PresencePacket>>,
}

/// Worker end of the replaceable presence slot.
pub struct PresenceInbox(Arc<ArrayQueue<PresencePacket>>);

impl PresenceInbox {
    /// Take the newest unpublished pose at the next network deadline.
    pub fn take(&self) -> Option<PresencePacket> {
        self.0.pop()
    }
}

impl RoomOutbox {
    /// Pair a bounded Tokio edit channel with a capacity-one, lock-free pose queue.
    pub fn new(edits: mpsc::Sender<OpBatch>) -> (Self, PresenceInbox) {
        let presence = Arc::new(ArrayQueue::new(1));
        let inbox = PresenceInbox(Arc::clone(&presence));
        (Self { edits, presence }, inbox)
    }
}

impl CollabTransport for RoomOutbox {
    fn try_submit(&self, batch: OpBatch) -> Result<(), SubmitError> {
        self.edits.try_send(batch).map_err(|error| match error {
            mpsc::error::TrySendError::Full(batch) => SubmitError::Full(batch),
            mpsc::error::TrySendError::Closed(batch) => SubmitError::Closed(batch),
        })
    }

    fn publish_presence(&self, packet: PresencePacket) {
        self.presence.force_push(packet);
    }
}
