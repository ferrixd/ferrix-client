//! Files, between the engine and the interface.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use ferrix_audio::{AudioError, Event};
use ferrix_core::{Fetched, FileProblem, Source, Want};
use ferrix_files::{Kind, Link, container, picture};
use ferrix_irc::format;
use serde_json::{Value, json};

use crate::request;

/// More files than this are not shown below one message.
const MOST: usize = 3;

/// The file behind `file:///…`, as the toolkit names it.
pub(crate) fn from_address(address: &str) -> Option<Source> {
    Some(Source::Path(url::Url::parse(address).ok()?.to_file_path().ok()?))
}

/// The picture in the clipboard.
pub(crate) fn from_clipboard() -> Option<Source> {
    let image = match arboard::Clipboard::new().and_then(|mut clipboard| clipboard.get_image()) {
        Ok(image) => image,
        Err(error) => {
            tracing::info!("no picture in the clipboard: {error}");
            return None;
        }
    };
    let (width, height) = (u32::try_from(image.width).ok()?, u32::try_from(image.height).ok()?);
    let data = picture::from_pixels(width, height, image.bytes.into_owned())?;
    Some(Source::Data { name: "picture.png".into(), mime: "image/png".into(), data: Arc::new(data) })
}

fn downloads() -> PathBuf {
    let dirs = directories::UserDirs::new();
    dirs.as_ref()
        .and_then(|dirs| dirs.download_dir().map(PathBuf::from))
        .or_else(|| dirs.as_ref().map(|dirs| dirs.home_dir().join("Downloads")))
        .unwrap_or_else(std::env::temp_dir)
}

pub(crate) fn want(want: request::Want) -> Want {
    match want {
        request::Want::Picture => Want::Picture(960),
        request::Want::Large => Want::Picture(2560),
        request::Want::Face => Want::Face(144),
        request::Want::Save => Want::Save(downloads()),
    }
}

fn want_name(want: &Want) -> &'static str {
    match want {
        Want::Picture(side) if *side > 960 => "large",
        Want::Picture(_) => "picture",
        Want::Face(_) => "face",
        Want::Save(_) => "save",
        Want::Content => "content",
    }
}

pub(crate) fn fetched(link: &str, want: &Want, result: &Result<Fetched, FileProblem>) -> Value {
    let mut value = match result {
        Ok(Fetched::Picture { name, picture }) => json!({
            "name": name,
            "source": format!("data:{};base64,{}", picture.mime, STANDARD.encode(&picture.data)),
            "width": picture.width,
            "height": picture.height,
        }),
        Ok(Fetched::Saved(path)) => json!({
            "path": path.display().to_string(),
            "folder": path.parent().and_then(|dir| url::Url::from_directory_path(dir).ok()).map(String::from),
        }),
        Ok(Fetched::Content(_)) => json!({}),
        Err(problem) => json!({ "problem": problem }),
    };
    value["what"] = json!("fetched");
    value["link"] = json!(link);
    value["want"] = json!(want_name(want));
    value
}

/// A voice message under a name with the time, as in the web client.
pub(crate) fn voice(data: Vec<u8>) -> Source {
    let now = jiff::Timestamp::now().strftime("%Y-%m-%dT%H-%M-%S");
    Source::Data { name: format!("voice-{now}Z.ogg"), mime: "audio/ogg".into(), data: Arc::new(data) }
}

pub(crate) fn sound(event: &Event) -> Value {
    let time = |time: &Duration| json!(u64::try_from(time.as_millis()).unwrap_or(0));
    let problem = |error: &AudioError| {
        let why = match error {
            AudioError::NoInput => "no-microphone",
            AudioError::NoOutput => "no-loudspeaker",
            AudioError::Format(_) => "format",
            AudioError::Device(_) | AudioError::Codec(_) => "device",
        };
        json!({ "why": why, "text": error.to_string() })
    };
    match event {
        Event::Playing { id, at, of } => {
            json!({ "what": "playing", "link": id, "at": time(at), "of": of.as_ref().map(time) })
        }
        Event::Stopped { id, at } => json!({ "what": "stopped", "link": id, "at": at.as_ref().map(time) }),
        Event::CannotPlay { id, error } => {
            json!({ "what": "stopped", "link": id, "at": null, "problem": problem(error) })
        }
        Event::Recording { time: now, level } => {
            json!({ "what": "recording", "time": time(now), "level": level })
        }
        Event::Recorded(_) => json!({ "what": "recorded" }),
        Event::CannotRecord(error) => json!({ "what": "recorded", "problem": problem(error) }),
    }
}

/// The files that a message leads to.
pub(crate) fn links(text: &str, voice: Option<&str>) -> Vec<Value> {
    let found = format::links(text).into_iter().filter_map(|address| {
        let encrypted = Link::parse(&address);
        let kind = encrypted.as_ref().map(|link| link.kind).or_else(|| Kind::of_address(&address))?;
        let place = encrypted.as_ref().map_or(address.as_str(), |link| &link.address);
        let name = if encrypted.is_some() { String::new() } else { container::clean_name(place) };
        Some(json!({
            "link": address,
            "address": place,
            "kind": kind,
            "encrypted": encrypted.is_some(),
            "name": name,
            "voice": voice.filter(|_| kind == Kind::Audio).and_then(read_voice),
        }))
    });
    found.take(MOST).collect()
}

/// `<milliseconds>.<bars>`, each bar a digit from `0` to `v`.
fn read_voice(tag: &str) -> Option<Value> {
    let (time, bars) = tag.split_once('.').unwrap_or((tag, ""));
    let duration: u32 = time.parse().ok().filter(|_| time.len() <= 9)?;
    let bars: Option<Vec<f64>> =
        bars.chars().take(128).map(|c| c.to_digit(32).map(|d| f64::from(d) / 31.0)).collect();
    Some(json!({ "duration": duration, "bars": bars? }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_files() {
        let key = "A".repeat(43);
        let found =
            links(&format!("da: https://a.b/files/1/encrypted#fxe1.a.{key} https://a.b/c"), Some("1500.0v"));
        assert_eq!(found.len(), 1);
        assert_eq!(found[0]["address"], "https://a.b/files/1/encrypted");
        assert_eq!(found[0]["voice"], json!({ "duration": 1500, "bars": [0.0, 1.0] }));
        assert_eq!(links("[x](https://a.b/c.png)", None)[0]["kind"], "image");
        assert!(read_voice("x.0").is_none() && read_voice("1.zz").is_none());
    }
}
