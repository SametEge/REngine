//! Shared editing of one project. A room puts all edits into one order, and everyone keeps
//! a copy that follows it. Edits, short-lived pictures of people and files travel over one
//! encrypted connection without waiting for each other.

pub mod change;
pub mod client;
pub mod depot;
mod gate;
pub mod link;
pub mod message;
pub mod outbox;
pub mod past;
pub mod replica;
pub mod seat;
pub mod wire;

pub use message::PROTOCOL_VERSION;
