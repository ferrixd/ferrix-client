//! Pictures of a call: camera, screen and VP8.

// Nothing gives pictures there yet; see `take/none.rs`.
#![cfg_attr(target_os = "freebsd", allow(dead_code))]

mod codec;
mod picture;
mod take;
mod watch;

pub use picture::Picture;
pub use take::{Surface, Taken, Taking, cameras, surfaces};
pub use watch::{Watch, Watched};

#[derive(Debug, thiserror::Error)]
pub enum VideoError {
    #[error("there is no camera")]
    NoCamera,
    /// The screen or window to show is gone.
    #[error("this cannot be shown any more")]
    Gone,
    #[cfg(not(target_os = "freebsd"))]
    #[error("the camera does not work: {0}")]
    Camera(#[from] nokhwa::NokhwaError),
    #[cfg(not(target_os = "freebsd"))]
    #[error("the screen cannot be recorded: {0}")]
    Screen(#[from] xcap::XCapError),
    #[error("{0}")]
    Codec(#[from] vpx_rs::Error),
    /// Nothing that can be shown.
    #[error("these pictures cannot be used: {0}")]
    Format(String),
}
