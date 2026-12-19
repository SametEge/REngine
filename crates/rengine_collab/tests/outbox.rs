//! Contract checks for the UI-to-worker boundary.

use rengine_collab::{CollabTransport, PresencePacket, RoomOutbox, SubmitError};
use rengine_core::OpBatch;
use tokio::sync::mpsc;

#[test]
fn a_slow_worker_preserves_edits_and_coalesces_presence() -> Result<(), Box<dyn std::error::Error>>
{
    let batch: OpBatch =
        serde_json::from_str(include_str!("../../../docs/examples/op-batch.json"))?;
    let mut pose: PresencePacket =
        serde_json::from_str(include_str!("../../../docs/examples/presence.json"))?;
    let (edits, mut queued) = mpsc::channel(1);
    let (outbox, latest) = RoomOutbox::new(edits);
    outbox.try_submit(batch.clone())?;
    assert!(
        matches!(outbox.try_submit(batch.clone()), Err(SubmitError::Full(edit)) if edit == batch)
    );
    outbox.publish_presence(pose);
    pose.sequence += 1;
    outbox.publish_presence(pose);
    assert_eq!(latest.take(), Some(pose));
    assert_eq!(latest.take(), None);
    assert_eq!(queued.try_recv()?, batch);
    drop(queued);
    assert!(
        matches!(outbox.try_submit(batch.clone()), Err(SubmitError::Closed(edit)) if edit == batch)
    );
    Ok(())
}
