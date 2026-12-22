//! Audio assets local to a single engine instance.

use kira::sound::static_sound::{StaticSoundData, StaticSoundHandle};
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
/// Owns the device and all sound instances of one running scene.
pub struct Playback {
    manager: kira::AudioManager<kira::DefaultBackend>,
    sounds: Vec<StaticSoundHandle>,
}
impl Playback {
    /// Create an output only when a scene has a clip to play.
    pub fn start() -> Option<Self> {
        let manager = kira::AudioManager::new(kira::AudioManagerSettings::default()).ok()?;
        Some(Self {
            manager,
            sounds: vec![],
        })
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
        let started = self.manager.play(sound);
        let playing = started.is_ok();
        self.sounds.extend(started);
        playing
    }
    /// Hold every sound at its place, or continue from there.
    pub fn pause(&mut self, paused: bool) {
        for sound in &mut self.sounds {
            if paused {
                sound.pause(kira::Tween::default());
            } else {
                sound.resume(kira::Tween::default());
            }
        }
    }
    /// Silence the output while the sounds keep running.
    pub fn mute(&mut self, muted: bool) {
        let volume = if muted {
            kira::Decibels::SILENCE
        } else {
            kira::Decibels::IDENTITY
        };
        self.manager
            .main_track()
            .set_volume(volume, kira::Tween::default());
    }
}
