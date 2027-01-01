//! The part of Ferrix that knows what is going on.
//!
//! [`session::Session`] is one network: it takes lines of the server and
//! requests of the person, and gives back lines to send and what has changed.
//! It does no I/O. [`engine`] runs the sessions, the connections and the
//! database. An interface only sends [`Command`]s and shows [`Update`]s.

mod batch;
mod buffer;
mod config;
pub mod engine;
pub mod input;
pub mod session;
pub mod vault;

pub use buffer::{Buffer, BufferKind, Member};
pub use config::{NetworkConfig, Problem};
pub use engine::{BufferId, BufferView, Command, Engine, NetworkView, Update};
pub use ferrix_storage::{ChatMessage, Delivery, EventKind, Hit, MessageKind, Reaction};
pub use session::{Notice, Phase};
