//! Files that are shared in messages.
//!
//! A file is encrypted on this device before it goes to the server; the key
//! is only in the link. See [`container`] for the format, which is that of the
//! web client of ferrixd.

pub mod code;
pub mod container;
pub mod metadata;
pub mod picture;
pub mod transfer;

pub use container::{Link, Opened};
pub use transfer::{TransferError, Transport};

/// The most a file may have, encrypted. The web client opens no larger ones.
pub const MAX_BYTES: usize = 128 * 1024 * 1024;

/// What a link leads to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Image,
    Audio,
    Video,
    File,
}

impl Kind {
    /// What a file of this type is.
    #[must_use]
    pub fn of_type(mime: &str) -> Self {
        let base = mime.split(';').next().unwrap_or_default().trim().to_ascii_lowercase();
        match base.as_str() {
            "image/png" | "image/jpeg" | "image/gif" | "image/webp" | "image/avif" => Self::Image,
            base if base.starts_with("audio/") => Self::Audio,
            base if base.starts_with("video/") => Self::Video,
            _ => Self::File,
        }
    }

    /// What a web address leads to, by its name alone.
    #[must_use]
    pub fn of_address(address: &str) -> Option<Self> {
        let path = url::Url::parse(address).ok()?.path().to_ascii_lowercase();
        let name = path.rsplit('/').next()?;
        let (stem, extension) = name.rsplit_once('.')?;
        Some(match extension {
            "png" | "jpg" | "jpeg" | "gif" | "webp" | "avif" => Self::Image,
            "ogg" | "opus" | "oga" | "mp3" | "m4a" | "wav" => Self::Audio,
            "webm" if stem.starts_with("voice-") => Self::Audio,
            "mp4" | "webm" | "mov" => Self::Video,
            _ => return None,
        })
    }
}

/// The type of a file, by its name.
#[must_use]
pub fn type_of(name: &str) -> &'static str {
    let extension = name.rsplit_once('.').map_or("", |(_, extension)| extension).to_ascii_lowercase();
    match extension.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "svg" => "image/svg+xml",
        "ogg" | "oga" | "opus" => "audio/ogg",
        "mp3" => "audio/mpeg",
        "m4a" => "audio/mp4",
        "wav" => "audio/wav",
        "flac" => "audio/flac",
        "mp4" | "m4v" => "video/mp4",
        "webm" => "video/webm",
        "mov" => "video/quicktime",
        "mkv" => "video/x-matroska",
        "pdf" => "application/pdf",
        "zip" => "application/zip",
        "gz" | "tgz" => "application/gzip",
        "json" => "application/json",
        "txt" | "log" | "md" | "toml" | "rs" | "c" | "h" | "py" | "sh" => "text/plain",
        "csv" => "text/csv",
        "htm" | "html" => "text/html",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds() {
        assert_eq!(Kind::of_address("https://a.b/x/Foto.JPG?a=b.c"), Some(Kind::Image));
        assert_eq!(Kind::of_address("https://a.b/voice-1.webm"), Some(Kind::Audio));
        assert_eq!(Kind::of_address("https://a.b/clip.webm"), Some(Kind::Video));
        assert_eq!(Kind::of_address("https://a.png/"), None);
        assert_eq!(Kind::of_type("image/svg+xml"), Kind::File);
        assert_eq!(Kind::of_type("Audio/OGG; codecs=opus"), Kind::Audio);
    }
}
