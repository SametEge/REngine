//! Everything a running scene needs without an editor, account, network or GPU: the rules,
//! the camera, asset decoding and the data format of an exported game. The editor's Play and
//! the standalone player run this same code, so an exported game behaves like its Play test.

pub mod course;
pub mod media;
pub mod package;
pub mod project;
pub mod trial;

mod character;
mod session;
mod view;

pub use character::Player;
pub use rengine_assets::{Locomotion, MAX_GLB_BYTES, Model};
pub use rengine_audio::{LocalClip, Playback};
pub use rengine_ecs::{FIXED_HZ, SimulationError};
pub use session::{Game, half_size, sounds, source};
pub use view::{FAR, NEAR, Ray, View};
