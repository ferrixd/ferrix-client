//! Calls between the clients of ferrixd.
//!
//! [`Calls`] is the signalling, without any I/O. The transport takes its
//! orders and carries sound and pictures, already encoded, encrypted from one
//! end to the other.

mod calls;
mod frames;
mod keys;
mod livekit;
mod model;
mod net;
mod peer;
mod seal;
mod server;
mod transport;

pub use calls::{Calls, Output};
pub use model::*;
pub use transport::{Control, Media, start};
