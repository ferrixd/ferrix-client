//! The encrypted form of a file, version 1 ("FXE1") of ferrixd.
//!
//! `FXE1`, a nonce of 12 bytes, and AES-256-GCM over: the length of the header
//! (4 bytes), the header (JSON with name, type and size), the content, and
//! zeros up to a length that says little about the real one (Padmé).

use aws_lc_rs::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use aws_lc_rs::rand;
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::{Deserialize, Serialize};
use zeroize::{Zeroize as _, Zeroizing};

use crate::Kind;

/// The content type of an encrypted upload.
pub const MIME: &str = "application/vnd.ferrix.encrypted";

const MAGIC: &[u8; 4] = b"FXE1";
const NONCE: usize = 12;
const TAG: usize = 16;
const KEY: usize = 32;
const MAX_HEADER: usize = 4096;
/// A key in a link: 32 bytes in base64url.
const KEY_TEXT: usize = 43;

/// Why a file cannot be opened or encrypted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ContainerError {
    #[error("this is no encrypted file")]
    NotEncrypted,
    #[error("the key is wrong, or somebody changed the file")]
    Wrong,
    #[error("the file is damaged")]
    Damaged,
    #[error("the encryption of this system does not work")]
    Crypto,
}

/// A link to an encrypted file.
#[derive(Clone, PartialEq, Eq)]
pub struct Link {
    /// What is fetched: the address without the key.
    pub address: String,
    pub kind: Kind,
    key: Zeroizing<String>,
}

impl std::fmt::Debug for Link {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Link({:?}, {})", self.kind, self.address)
    }
}

impl Link {
    /// Takes a link apart; `None` if it leads to something else.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let (address, fragment) = text.split_once("#fxe1.")?;
        let (kind, key) = fragment.split_once('.')?;
        let kind = match kind {
            "i" => Kind::Image,
            "a" => Kind::Audio,
            "v" => Kind::Video,
            "f" => Kind::File,
            _ => return None,
        };
        let good = key.len() == KEY_TEXT
            && key.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
            && (address.starts_with("https://") || address.starts_with("http://"));
        good.then(|| Self { address: address.to_owned(), kind, key: Zeroizing::new(key.to_owned()) })
    }

    /// The link to share, with the key.
    #[must_use]
    pub fn text(&self) -> String {
        let kind = match self.kind {
            Kind::Image => 'i',
            Kind::Audio => 'a',
            Kind::Video => 'v',
            Kind::File => 'f',
        };
        format!("{}#fxe1.{kind}.{}", self.address, *self.key)
    }
}

/// A decrypted file. Its name and type are what the sender says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Opened {
    pub name: String,
    pub mime: String,
    pub content: Vec<u8>,
}

/// An encrypted file, and the key for its link.
pub struct Sealed {
    pub body: Vec<u8>,
    pub kind: Kind,
    key: Zeroizing<String>,
}

impl std::fmt::Debug for Sealed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Sealed({:?}, {} bytes)", self.kind, self.body.len())
    }
}

impl Sealed {
    /// The link, once the server has said where the file is.
    #[must_use]
    pub fn link(&self, address: &str) -> Link {
        let address = address.split('#').next().unwrap_or_default().to_owned();
        Link { address, kind: self.kind, key: self.key.clone() }
    }
}

#[derive(Serialize, Deserialize)]
struct Header {
    n: String,
    t: String,
    s: u64,
}

/// Rounds a length up so that only its order of magnitude stays visible.
#[must_use]
pub const fn padme(len: u64) -> u64 {
    if len < 2 {
        return len;
    }
    let e = len.ilog2();
    let s = if e == 0 { 1 } else { e.ilog2() + 1 };
    let mask = (1_u64 << (e - s)) - 1;
    (len + mask) & !mask
}

/// Encrypts a file with a new key.
///
/// # Errors
///
/// Only when the system has no randomness, or the name is absurdly long.
pub fn seal(content: &[u8], name: &str, mime: &str) -> Result<Sealed, ContainerError> {
    let header = Header { n: clean_name(name), t: mime.to_owned(), s: content.len() as u64 };
    let header = serde_json::to_vec(&header).map_err(|_| ContainerError::Damaged)?;
    let length = u32::try_from(header.len()).map_err(|_| ContainerError::Damaged)?;
    if header.len() > MAX_HEADER {
        return Err(ContainerError::Damaged);
    }
    let plain = 4 + header.len() + content.len();
    let padded = usize::try_from(padme(plain as u64)).map_err(|_| ContainerError::Damaged)?;

    let mut raw = Zeroizing::new([0_u8; KEY]);
    let mut nonce = [0_u8; NONCE];
    rand::fill(&mut *raw).and_then(|()| rand::fill(&mut nonce)).map_err(|_| ContainerError::Crypto)?;
    let key = UnboundKey::new(&AES_256_GCM, &*raw).map_err(|_| ContainerError::Crypto)?;

    let start = MAGIC.len() + NONCE;
    let mut body = Vec::with_capacity(start + padded + TAG);
    body.extend_from_slice(MAGIC);
    body.extend_from_slice(&nonce);
    body.extend_from_slice(&length.to_be_bytes());
    body.extend_from_slice(&header);
    body.extend_from_slice(content);
    body.resize(start + padded, 0);
    let tag = LessSafeKey::new(key)
        .seal_in_place_separate_tag(
            Nonce::assume_unique_for_key(nonce),
            Aad::from(MAGIC),
            body.get_mut(start..).unwrap_or_default(),
        )
        .map_err(|_| ContainerError::Crypto)?;
    body.extend_from_slice(tag.as_ref());
    Ok(Sealed { body, kind: Kind::of_type(mime), key: Zeroizing::new(URL_SAFE_NO_PAD.encode(*raw)) })
}

/// Decrypts what a link leads to.
///
/// # Errors
///
/// See [`ContainerError`]. Nothing of a changed file is given out.
pub fn open(mut data: Vec<u8>, link: &Link) -> Result<Opened, ContainerError> {
    let start = MAGIC.len() + NONCE;
    if data.len() < start + TAG + 4 || !data.starts_with(MAGIC) {
        return Err(ContainerError::NotEncrypted);
    }
    let mut raw = URL_SAFE_NO_PAD.decode(link.key.as_bytes()).map_err(|_| ContainerError::Wrong)?;
    let key = UnboundKey::new(&AES_256_GCM, &raw).map_err(|_| ContainerError::Wrong);
    raw.zeroize();
    let mut nonce = [0_u8; NONCE];
    nonce.copy_from_slice(data.get(MAGIC.len()..start).unwrap_or_default());
    let plain = LessSafeKey::new(key?)
        .open_in_place(
            Nonce::assume_unique_for_key(nonce),
            Aad::from(MAGIC),
            data.get_mut(start..).unwrap_or_default(),
        )
        .map_err(|_| ContainerError::Wrong)?;
    let (length, rest) = plain.split_first_chunk::<4>().ok_or(ContainerError::Damaged)?;
    let length = u32::from_be_bytes(*length) as usize;
    let (header, rest) =
        rest.split_at_checked(length).filter(|_| length <= MAX_HEADER).ok_or(ContainerError::Damaged)?;
    let header: Header = serde_json::from_slice(header).map_err(|_| ContainerError::Damaged)?;
    let size = usize::try_from(header.s).map_err(|_| ContainerError::Damaged)?;
    let content = rest.get(..size).ok_or(ContainerError::Damaged)?.to_vec();
    data.zeroize();
    Ok(Opened { name: clean_name(&header.n), mime: header.t.chars().take(200).collect(), content })
}

/// A name for a file without paths, control characters, and characters that
/// some systems do not want or that turn the text around.
#[must_use]
pub fn clean_name(name: &str) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let clean: String = last
        .chars()
        .filter(|&c| {
            !c.is_control()
                && !matches!(c, '"' | '<' | '>' | ':' | '|' | '?' | '*')
                && !matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
        .take(128)
        .collect();
    let clean = clean.trim().trim_start_matches('.').trim_end_matches(['.', ' ']);
    if clean.is_empty() { "file".to_owned() } else { clean.to_owned() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pads_like_the_web_client() {
        // From `padme` of ferrixd's web client.
        for (len, padded) in
            [(0, 0), (1, 1), (2, 2), (9, 10), (100, 104), (1000, 1024), (1_000_000, 1_015_808)]
        {
            assert_eq!(padme(len), padded, "{len}");
        }
    }

    #[test]
    fn there_and_back() {
        let sealed = seal(b"Hallo Welt", "../Grüße.png", "image/png").unwrap();
        assert!(!sealed.body.windows(5).any(|w| w == b"Hallo"));
        let link = sealed.link("https://a.b/files/1/encrypted");
        let text = link.text();
        assert!(text.starts_with("https://a.b/files/1/encrypted#fxe1.i."), "{text}");
        assert_eq!(Link::parse(&text), Some(link.clone()));
        let opened = open(sealed.body.clone(), &link).unwrap();
        assert_eq!((opened.name.as_str(), opened.mime.as_str()), ("Grüße.png", "image/png"));
        assert_eq!(opened.content, b"Hallo Welt");

        let mut changed = sealed.body.clone();
        changed[30] ^= 1;
        assert_eq!(open(changed, &link), Err(ContainerError::Wrong));
        let other = seal(b"x", "x", "x").unwrap().link("https://a.b/");
        assert_eq!(open(sealed.body, &other), Err(ContainerError::Wrong));
        assert_eq!(open(vec![0; 100], &link), Err(ContainerError::NotEncrypted));
        assert!(!format!("{link:?}").contains(&*link.key));
    }

    #[test]
    fn names_are_harmless() {
        assert_eq!(clean_name("..\\..\\x\u{202e}gpj.exe"), "xgpj.exe");
        assert_eq!(clean_name("/etc/"), "file");
        assert_eq!(clean_name(".bashrc"), "bashrc");
    }
}
