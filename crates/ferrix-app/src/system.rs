//! What a phone does for Ferrix, and what it says by itself.
//!
//! Java answers for Android, see the crate `ferrix-android`. Other systems
//! have no answer to anything.

#[cfg(not(target_os = "android"))]
use serde_json::Value;

#[cfg(target_os = "android")]
pub(crate) use ferrix_android::{ask, hang_up, listen};

#[cfg(not(target_os = "android"))]
pub(crate) const fn ask(_what: &str, _with: &Value) -> Option<String> {
    None
}

#[cfg(not(target_os = "android"))]
pub(crate) fn listen(_listener: impl Fn(String) + Send + 'static) {}

#[cfg(not(target_os = "android"))]
pub(crate) const fn hang_up() {}
