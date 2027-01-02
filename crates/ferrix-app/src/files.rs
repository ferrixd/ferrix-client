//! Files, between the engine and the interface.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use ferrix_audio::{AudioError, Event};
use ferrix_core::{ChatMessage, Fetched, FileProblem, Source, Want};
use ferrix_files::{Kind, Link, Opened, container, picture};
use ferrix_irc::format;
use serde_json::{Value, json};
use tempfile::TempDir;

use crate::{request, system};

/// More files than this are not shown below one message.
const MOST: usize = 3;

/// The file behind `file:///…`, as the toolkit names it.
pub(crate) fn path(address: &str) -> Option<PathBuf> {
    if address.starts_with("content:") {
        // Android gives out no paths: this is a copy.
        return system::ask("take", &json!({ "address": address })).map(PathBuf::from);
    }
    url::Url::parse(address).ok()?.to_file_path().ok()
}

pub(crate) fn from_address(address: &str) -> Option<Source> {
    path(address).map(Source::Path)
}

/// Whether opening this file would run something, whatever else its name says:
/// `picture.jpg.exe` is a program.
fn is_program(path: &std::path::Path) -> bool {
    const RUN: &str = "app apk appimage appx bat cmd com cpl deb desktop dll dmg exe gadget hta inf jar js jse \
        lnk msc msi msix msp pif pkg ps1 py pyw reg rpm run scf scr sh url vbe vbs workflow wsf wsh";
    let extension = path.extension().and_then(|extension| extension.to_str()).unwrap_or_default();
    RUN.split_ascii_whitespace().any(|known| known.eq_ignore_ascii_case(extension))
}

/// There is no way to it yet.
#[cfg(any(target_os = "android", target_os = "ios"))]
pub(crate) fn from_clipboard() -> Option<Source> {
    None
}

/// The picture in the clipboard.
#[cfg(not(any(target_os = "android", target_os = "ios")))]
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

pub(crate) fn downloads() -> PathBuf {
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
            "program": is_program(path),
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

/// Whether this is a container of videos. A player would also follow lists of
/// addresses, and tell their hosts about the person.
fn is_film(content: &[u8]) -> bool {
    content.get(4..8) == Some(b"ftyp")
        || [&b"\x1a\x45\xdf\xa3"[..], b"OggS"].iter().any(|m| content.starts_with(m))
}

/// Puts a video where the player of the toolkit can read it, and nobody else:
/// in memory where the system has such a place for programs.
fn film_file(opened: &Opened) -> std::io::Result<(TempDir, PathBuf)> {
    let runtime = directories::BaseDirs::new().and_then(|dirs| dirs.runtime_dir().map(PathBuf::from));
    let make = |place: PathBuf| {
        let mut builder = tempfile::Builder::new();
        builder.prefix("ferrix-");
        #[cfg(unix)]
        builder.permissions(std::os::unix::fs::PermissionsExt::from_mode(0o700));
        let dir = builder.tempdir_in(place)?;
        let path = dir.path().join("video");
        std::fs::write(&path, &opened.content)?;
        Ok((dir, path))
    };
    // There may be too little memory for it.
    runtime.map_or_else(
        || make(std::env::temp_dir()),
        |dir| make(dir).or_else(|_: std::io::Error| make(std::env::temp_dir())),
    )
}

pub(crate) fn film(link: &str, result: &Result<Fetched, FileProblem>) -> (Value, Option<TempDir>) {
    let problem = |problem: Value| (json!({ "what": "film", "link": link, "problem": problem }), None);
    match result {
        Ok(Fetched::Content(opened)) if is_film(&opened.content) => match film_file(opened) {
            Ok((dir, path)) => {
                let source = url::Url::from_file_path(path).ok().map(String::from);
                (json!({ "what": "film", "link": link, "source": source }), Some(dir))
            }
            Err(error) => problem(json!({ "why": "not-saved", "text": error.to_string() })),
        },
        Ok(_) => problem(json!({ "why": "format", "text": "" })),
        Err(other) => problem(json!(other)),
    }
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

/// The files of a message, each with who shared it and when.
pub(crate) fn items(message: &ChatMessage) -> Vec<Value> {
    let mut all = links(&message.text, message.voice.as_deref());
    for item in &mut all {
        item["id"] = json!(message.id);
        item["nick"] = json!(message.nick);
        item["time"] = json!(message.time);
    }
    all
}

/// A photo of the camera, to be shared.
pub(crate) fn photo((width, height, pixels): (u32, u32, Vec<u8>)) -> Option<Source> {
    let photo = picture::photo(width, height, pixels)?;
    let now = jiff::Timestamp::now().strftime("%Y-%m-%dT%H-%M-%S");
    let name = format!("photo-{now}Z.jpg");
    Some(Source::Data { name, mime: photo.mime.into(), data: Arc::new(photo.data) })
}

/// The text of a QR code in a picture file.
pub(crate) fn code(path: &std::path::Path) -> Option<String> {
    // Pictures of screens and cameras are smaller than this.
    const LARGEST: u64 = 32 * 1024 * 1024;
    let about = std::fs::metadata(path).ok().filter(|about| about.is_file() && about.len() <= LARGEST)?;
    tracing::debug!("looking for a code in {} bytes", about.len());
    ferrix_files::code::read(&std::fs::read(path).ok()?)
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
    fn a_film_is_gone_afterwards() {
        let opened = |content: &[u8]| {
            let (name, mime) = ("../x.webm".into(), String::new());
            Ok(Fetched::Content(Arc::new(Opened { name, mime, content: content.into() })))
        };
        let (event, dir) = film("l", &opened(b"\x1a\x45\xdf\xa3..."));
        let path = url::Url::parse(event["source"].as_str().unwrap()).unwrap().to_file_path().unwrap();
        assert!(path.exists() && path.starts_with(dir.as_ref().unwrap().path()));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = dir.as_ref().unwrap().path().metadata().unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o700);
        }
        drop(dir);
        assert!(!path.exists());
        let (event, dir) = film("l", &opened(b"#EXTM3U\nhttps://a.b/"));
        assert!(event["problem"]["why"] == "format" && dir.is_none());
    }

    #[test]
    fn knows_programs_by_their_last_extension() {
        for (name, program) in [("a.jpg.EXE", true), ("a.exe.jpg", false), ("run", false), ("b.sh", true)] {
            assert_eq!(is_program(name.as_ref()), program, "{name}");
        }
    }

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
