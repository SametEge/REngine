//! Physics state owned exclusively by a Play session.

use std::collections::BTreeMap;

use rapier3d::prelude::{ColliderSet, RigidBodyHandle, RigidBodySet};
use rengine_core::EntityUid;

/// Disposable Rapier storage and its lookup from authoring identities.
#[derive(Default)]
pub struct PhysicsWorld {
    /// Bodies in this simulation.
    pub bodies: RigidBodySet,
    /// Colliders in this simulation.
    pub colliders: ColliderSet,
    /// Mapping rebuilt for each Play session.
    pub by_entity: BTreeMap<EntityUid, RigidBodyHandle>,
}
