//! Audio assets local to a single engine instance.

use kira::sound::static_sound::StaticSoundData;
use rengine_assets::{AssetPool, Handle};

/// Decoded clips shared across sound instances.
pub type ClipPool = AssetPool<StaticSoundData>;

/// Local reference to a decoded clip. Do not persist it in a scene.
pub type ClipHandle = Handle<StaticSoundData>;
