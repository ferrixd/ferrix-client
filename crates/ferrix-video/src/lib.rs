//! Pictures of a call: camera, screen and VP8.

// Not every system gives pictures in all of these forms; see `take.rs`.
#![cfg_attr(any(target_os = "freebsd", target_os = "android", target_os = "ios"), allow(dead_code))]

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
    #[cfg(not(any(target_os = "freebsd", target_os = "android", target_os = "ios")))]
    #[error("the camera does not work: {0}")]
    Camera(#[from] nokhwa::NokhwaError),
    #[cfg(not(any(target_os = "freebsd", target_os = "android", target_os = "ios")))]
    #[error("the screen cannot be recorded: {0}")]
    Screen(#[from] xcap::XCapError),
    #[error("{0}")]
    Codec(#[from] vpx_rs::Error),
    /// Nothing that can be shown.
    #[error("these pictures cannot be used: {0}")]
    Format(String),
}
