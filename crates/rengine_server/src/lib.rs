//! A private room for one project. It decides the order of all edits, checks every
//! permission and keeps the shared files. It needs no window, graphics card or AI account,
//! so it runs inside the editor of the owner as well as on its own.

mod host;
mod limits;
pub mod project;
mod room;
#[cfg(test)]
mod sample;
mod store;

pub use host::Host;
pub use store::{RoomError, Setup, create, running};

/// Port of a room when the owner chooses no other one.
pub const PORT: u16 = 47_800;
