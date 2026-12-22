//! Audio assets local to a single engine instance.

use kira::sound::static_sound::StaticSoundData;
use rengine_assets::{AssetPool, Handle};

/// Decoded clips shared across sound instances.
pub type ClipPool = AssetPool<StaticSoundData>;

/// Local reference to a decoded clip. Do not persist it in a scene.
pub type ClipHandle = Handle<StaticSoundData>;

/// Decoded once by the import worker. Clones share the frame buffer.
#[derive(Clone)]
pub struct LocalClip(StaticSoundData);
impl LocalClip {
    /// Decode an already size-limited local PCM WAV.
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        StaticSoundData::from_cursor(std::io::Cursor::new(bytes.to_vec()))
            .ok()
            .map(Self)
    }
}
/// Owns the device and all sound instances for one playtest.
pub struct Playback(kira::AudioManager<kira::DefaultBackend>);
impl Playback {
    /// Create an output only when a scene has a clip to play.
    pub fn start() -> Option<Self> {
        kira::AudioManager::new(kira::AudioManagerSettings::default())
            .ok()
            .map(Self)
    }
    /// Enqueue a bounded local sound at the configured gain.
    pub fn play(&mut self, clip: &LocalClip, gain_db: i8, looped: bool) -> bool {
        let mut sound = clip
            .0
            .clone()
            .volume(kira::Decibels(f32::from(gain_db.clamp(-60, 0))));
        if looped {
            sound = sound.loop_region(..);
        }
        self.0.play(sound).is_ok()
    }
}
