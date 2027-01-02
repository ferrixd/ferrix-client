//! Passkeys outside of Ferrix: on security keys, and wherever the system keeps
//! them.
//!
//! Everything here waits for the person, so it belongs into a thread of its
//! own.

#[cfg(not(windows))]
mod usb;
#[cfg(windows)]
mod windows;

#[cfg(not(windows))]
pub use usb::UsbKey as Keys;
#[cfg(windows)]
pub use windows::SystemKeys as Keys;
