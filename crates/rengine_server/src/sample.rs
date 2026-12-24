//! Small pieces of a project for the unit tests.

use rengine_collab::change::Change;
use rengine_core::{EntityUid, Kind, Resource, SceneEntity, Shape, Transform};

/// Result of a test.
pub(crate) type Outcome<T = ()> = Result<T, Box<dyn std::error::Error>>;

pub(crate) fn cube(name: &str) -> SceneEntity {
    SceneEntity {
        components: Default::default(),
        gameplay: None,
        name: name.into(),
        shape: Shape::Cube,
        transform: Transform {
            translation: [0.25, 1.5, -3.],
            rotation: [0., 0., 0., 1.],
            scale: [1.; 3],
        },
        color: [0.5; 3],
    }
}

/// Entry of the file catalog.
pub(crate) fn listed(name: &str, kind: Kind) -> Resource {
    Resource {
        source: EntityUid::generate(),
        digest: [200; 32],
        name: name.into(),
        kind,
        scale: 1.,
        z_up: false,
        preserve_tint: false,
        looped: false,
        gain_db: 0,
    }
}

/// Create an object.
pub(crate) fn spawn(scene: &str, data: SceneEntity) -> Change {
    Change::Object {
        scene: scene.into(),
        id: EntityUid::generate(),
        before: None,
        after: Some(Box::new(data)),
    }
}

/// Create or delete a scene.
pub(crate) fn scene(name: &str, exists: bool) -> Change {
    let name = name.into();
    Change::Scene { name, exists }
}
