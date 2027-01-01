//! What a client needs to know about the IRC protocol, without any I/O.
//!
//! This crate is the only one that uses `ferrix-protocol`, the parser of
//! ferrixd. Its API may change with every release of ferrixd; [`Message`]
//! keeps such a change away from the rest of the client.

pub mod caps;
pub mod casemap;
pub mod format;
pub mod isupport;
pub mod message;
pub mod time;

pub use caps::{CapSet, Support};
pub use casemap::CaseMapping;
pub use isupport::Isupport;
pub use message::{Message, MessageError, Source};
