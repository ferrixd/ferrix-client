//! For systems where nothing reaches the cameras and screens yet: FreeBSD and
//! iOS.
//! Calls have sound there, and show the pictures of others.

use super::{PATTERN, Sender, Surface, Taken, Wish, pattern};
use crate::VideoError;

/// The names of the cameras that there are.
#[must_use]
pub fn cameras() -> Vec<String> {
    if cfg!(feature = "pattern") { vec![PATTERN.into()] } else { Vec::new() }
}

/// The screens and windows that can be shown: none.
#[must_use]
pub const fn surfaces() -> Vec<Surface> {
    Vec::new()
}

pub(super) fn camera(_name: &str, wish: &Wish, tell: &impl Fn(Taken)) -> Result<(), VideoError> {
    if cfg!(feature = "pattern") {
        return pattern(wish, &mut Sender::new(wish, tell, false));
    }
    Err(VideoError::NoCamera)
}

pub(super) const fn screen(_id: &str, _wish: &Wish, _tell: &impl Fn(Taken)) -> Result<(), VideoError> {
    Err(VideoError::Gone)
}
