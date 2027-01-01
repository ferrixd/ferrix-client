//! Message encryption between the clients of ferrixd.
//!
//! This speaks the format of the web client: MLS groups with one sender,
//! devices that an account key certifies, and handshakes through the mailbox
//! of the server.

mod engine;
mod identity;
mod mls;
mod suite;
mod wire;

pub use engine::{
    Bundle, Change, DeviceState, Directory, DirectoryError, Engine, Error, Fits, Letter, Listed, Locked,
    Mail, News, Opened, OwnDevice, Reader, Safety, Sealed, Standing, Status, Store, StoreError, Trust,
};
pub use wire::{Content, DATA_TAG, FALLBACK_TEXT, MESSAGE_TAG, Pin, Place, UPLOAD_TAG, cut_text};

#[cfg(test)]
mod vectors;

#[cfg(test)]
mod tests;
