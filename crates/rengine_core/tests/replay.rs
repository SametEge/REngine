//! Verify the public batch fixture and atomic replay boundary.

use rengine_core::{EntityUid, OpBatch, ProjectSnapshot, SceneError, SceneOp};
use std::error::Error;

const EXAMPLE: &str = include_str!("../../../docs/examples/op-batch.json");

#[test]
fn replicas_replay_the_documented_batch_in_order() -> Result<(), Box<dyn Error>> {
    let batch: OpBatch = serde_json::from_str(EXAMPLE)?;
    let mut first = ProjectSnapshot::default();
    let mut second = ProjectSnapshot::default();
    first.apply(&batch)?;
    second.apply(&serde_json::from_slice(&serde_json::to_vec(&batch)?)?)?;
    assert_eq!(serde_json::to_vec(&first)?, serde_json::to_vec(&second)?);
    assert_eq!(first.revision(), 1);
    let gate = first.entities().values().next().ok_or("missing gate")?;
    assert_eq!(gate.transform.translation, [0.0, 1.0, -5.0]);
    assert_eq!(first.apply(&batch), Err(SceneError::Conflict));
    assert_eq!(first, second);
    Ok(())
}

#[test]
fn a_late_failure_rolls_back_the_entire_edit() -> Result<(), Box<dyn Error>> {
    let mut batch: OpBatch = serde_json::from_str(EXAMPLE)?;
    let mut snapshot = ProjectSnapshot::default();
    snapshot.apply(&batch)?;
    let before = snapshot.clone();
    let entity = *snapshot.entities().keys().next().ok_or("missing gate")?;
    batch.base_revision = 1;
    batch.ops = vec![SceneOp::DeleteEntity { entity }; 2];
    assert_eq!(snapshot.apply(&batch), Err(SceneError::MissingEntity));
    assert_eq!(snapshot, before);
    Ok(())
}

#[test]
fn invalid_identity_and_undeclared_payload_fields_are_rejected() {
    assert!(
        serde_json::from_str::<EntityUid>(r#""00000000-0000-0000-0000-000000000000""#).is_err()
    );
    let injected = EXAMPLE.replacen('{', r#"{"provider_key":"forbidden","#, 1);
    assert!(serde_json::from_str::<OpBatch>(&injected).is_err());
}

#[test]
fn invalid_rotations_and_non_finite_coordinates_never_commit() -> Result<(), Box<dyn Error>> {
    let mut batch: OpBatch = serde_json::from_str(EXAMPLE)?;
    let mut snapshot = ProjectSnapshot::default();
    for value in [0.0, f32::NAN, f32::INFINITY] {
        if let Some(SceneOp::UpdateTransform { transform, .. }) = batch.ops.last_mut() {
            transform.rotation[3] = value;
            if !value.is_finite() {
                transform.translation[0] = value;
            }
        }
        assert_eq!(snapshot.apply(&batch), Err(SceneError::InvalidTransform));
        assert_eq!(snapshot, ProjectSnapshot::default());
    }
    Ok(())
}
