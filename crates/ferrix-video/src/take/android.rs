//! The cameras and the screen of Android.

use std::sync::mpsc::{RecvTimeoutError, sync_channel};
use std::time::Duration;

use ferrix_android::{Frame, From};
use serde_json::json;

use super::{PATTERN, Sender, Surface, Taken, Wish, pattern, show};
use crate::VideoError;
use crate::picture::Yuv;

/// A camera that is silent for so long does not work.
const PATIENCE: Duration = Duration::from_secs(5);

/// The names of the cameras that there are.
#[must_use]
pub fn cameras() -> Vec<String> {
    let found = ferrix_android::ask("cameras", &json!({}));
    let mut names: Vec<String> =
        found.and_then(|found| serde_json::from_str(&found).ok()).unwrap_or_default();
    if cfg!(feature = "pattern") {
        names.push(PATTERN.into());
    }
    names
}

/// The whole screen. Android asks the person what to show of it.
#[must_use]
pub fn surfaces() -> Vec<Surface> {
    vec![Surface { id: "screen".into(), name: String::new(), window: false, picture: None }]
}

/// Ends the pictures with this value.
struct Open(From);

impl Drop for Open {
    fn drop(&mut self) {
        let what = if self.0 == From::Camera { "camera-close" } else { "screen-close" };
        ferrix_android::ask(what, &json!({}));
        ferrix_android::look_away(self.0);
    }
}

/// Starts the pictures. They come through the channel, and only as fast as
/// they are taken out.
fn open(from: From, what: &str, with: &serde_json::Value) -> Option<(Open, std::sync::mpsc::Receiver<Yuv>)> {
    let (send, pictures) = sync_channel(1);
    ferrix_android::view(from, move |frame| {
        let picture = match frame {
            Frame::Yuv(it) => Yuv::from_planes((it.width, it.height), [it.y, it.u, it.v], it.step, it.turn),
            Frame::Rgba { width, height, data, line } => Yuv::from_lines(width, height, data, line),
        };
        match picture {
            Ok(picture) => drop(send.try_send(picture)),
            Err(error) => tracing::debug!("a picture of Android: {error}"),
        }
    });
    let open = Open(from);
    // (This waits while Android asks the person.)
    (ferrix_android::ask(what, with).as_deref() == Some("yes")).then_some((open, pictures))
}

pub(super) fn camera(name: &str, wish: &Wish, tell: &impl Fn(Taken)) -> Result<(), VideoError> {
    let mut sender = Sender::new(wish, tell, false);
    if cfg!(feature = "pattern") && name == PATTERN {
        return pattern(wish, &mut sender);
    }
    let (_open, pictures) =
        open(From::Camera, "camera-open", &json!({ "name": name })).ok_or(VideoError::NoCamera)?;
    while !wish.ends() {
        let picture = pictures.recv_timeout(PATIENCE).map_err(|_| VideoError::NoCamera)?;
        sender.new_picture(&picture)?;
    }
    Ok(())
}

pub(super) fn screen(_id: &str, wish: &Wish, tell: &impl Fn(Taken)) -> Result<(), VideoError> {
    let mut sender = Sender::new(wish, tell, true);
    let (_open, pictures) = open(From::Screen, "screen-open", &json!({})).ok_or(VideoError::Gone)?;
    show(wish, &mut sender, |wait| match pictures.recv_timeout(wait) {
        Ok(picture) => Ok(Some(picture)),
        // Java stops to send when the person ends it in the bar of Android.
        Err(RecvTimeoutError::Timeout) => {
            let on = ferrix_android::ask("screen-on", &json!({}));
            if on.as_deref() == Some("yes") { Ok(None) } else { Err(VideoError::Gone) }
        }
        Err(RecvTimeoutError::Disconnected) => Err(VideoError::Gone),
    })
}
