//! Encrypts the frames of sound and pictures between the codec and the
//! transport.
//!
//! The first bytes of a frame stay readable, because whoever splits it into
//! packets has to see them. They cannot be changed unnoticed.

use std::collections::HashMap;

use aws_lc_rs::aead::{AES_256_GCM, Aad, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};
use aws_lc_rs::hkdf::{HKDF_SHA256, Salt};
use aws_lc_rs::rand;

use crate::keys::{KeyError, MediaKey, expand};

/// The end of a frame between two people.
const DIRECT: u8 = 0x01;

const TAG: usize = 16;

/// How the keys of a media server are numbered.
pub(crate) const KEYRING: u8 = 16;

fn aes(key: &MediaKey) -> Result<LessSafeKey, KeyError> {
    Ok(LessSafeKey::new(UnboundKey::new(&AES_256_GCM, key.as_ref())?))
}

/// The key that the frames of LiveKit are encrypted with.
fn livekit(key: &MediaKey) -> Result<LessSafeKey, KeyError> {
    let prk = Salt::new(HKDF_SHA256, b"LKFrameEncryptionKey").extract(key.as_ref());
    aes(&expand(&prk, &[0; 128])?)
}

fn header(frame: &[u8], video: bool) -> usize {
    match (video, frame.first()) {
        (false, _) => 1,
        // The lowest bit of VP8 says that it needs the picture before it.
        (true, Some(first)) if first & 1 == 0 => 10,
        (true, _) => 3,
    }
}

fn seal(key: &LessSafeKey, frame: &[u8], video: bool, trailer: &[u8]) -> Option<Vec<u8>> {
    let header = header(frame, video).min(frame.len());
    let mut iv = [0; NONCE_LEN];
    rand::fill(&mut iv).ok()?;
    let mut out = Vec::with_capacity(frame.len() + TAG + NONCE_LEN + trailer.len());
    out.extend_from_slice(frame);
    let (readable, secret) = out.split_at_mut(header);
    let tag = key
        .seal_in_place_separate_tag(Nonce::assume_unique_for_key(iv), Aad::from(&*readable), secret)
        .ok()?;
    out.extend_from_slice(tag.as_ref());
    out.extend_from_slice(&iv);
    out.extend_from_slice(trailer);
    Some(out)
}

/// `frame` is without its trailer.
fn open(key: &LessSafeKey, frame: &[u8], video: bool) -> Option<Vec<u8>> {
    let header = header(frame, video);
    let (sealed, iv) = frame.split_last_chunk::<NONCE_LEN>()?;
    if sealed.len() < header + TAG {
        return None;
    }
    let mut out = sealed.to_vec();
    let (readable, secret) = out.split_at_mut(header);
    key.open_in_place(Nonce::assume_unique_for_key(*iv), Aad::from(&*readable), secret).ok()?;
    out.truncate(sealed.len() - TAG);
    Some(out)
}

/// What is done with the frames of one connection.
#[derive(Debug, Default)]
pub(crate) enum Cipher {
    /// Nothing goes through before there is a key.
    #[default]
    Waiting,
    /// The transport alone is encrypted.
    Plain,
    Direct {
        send: LessSafeKey,
        receive: LessSafeKey,
    },
}

impl Cipher {
    pub(crate) fn direct(send: &MediaKey, receive: &MediaKey) -> Result<Self, KeyError> {
        Ok(Self::Direct { send: aes(send)?, receive: aes(receive)? })
    }

    pub(crate) fn seal(&self, frame: &[u8], video: bool) -> Option<Vec<u8>> {
        match self {
            Self::Waiting => None,
            Self::Plain => Some(frame.to_vec()),
            Self::Direct { send, .. } => seal(send, frame, video, &[DIRECT]),
        }
    }

    pub(crate) fn open(&self, frame: &[u8], video: bool) -> Option<Vec<u8>> {
        match self {
            Self::Waiting => None,
            Self::Plain => Some(frame.to_vec()),
            Self::Direct { receive, .. } => match frame.split_last() {
                Some((&DIRECT, sealed)) => open(receive, sealed, video),
                _ => None,
            },
        }
    }
}

/// The keys of everybody in a call with a media server.
#[derive(Debug, Default)]
pub(crate) struct Ring {
    /// Ours, with its number.
    ours: Option<(LessSafeKey, u8)>,
    theirs: HashMap<String, HashMap<u8, LessSafeKey>>,
}

impl Ring {
    pub(crate) fn set_ours(&mut self, key: &MediaKey, index: u8) -> Result<(), KeyError> {
        self.ours = Some((livekit(key)?, index % KEYRING));
        Ok(())
    }

    pub(crate) fn set(&mut self, who: &str, key: &MediaKey, index: u8) -> Result<(), KeyError> {
        let key = livekit(key)?;
        self.theirs.entry(who.to_owned()).or_default().insert(index % KEYRING, key);
        Ok(())
    }

    /// Whether there is any key of somebody.
    pub(crate) fn knows(&self, who: &str) -> bool {
        self.theirs.contains_key(who)
    }

    pub(crate) fn seal(&self, frame: &[u8], video: bool) -> Option<Vec<u8>> {
        let (key, index) = self.ours.as_ref()?;
        seal(key, frame, video, &[NONCE_LEN as u8, *index])
    }

    /// `injected` ends the frames that the server makes itself: they are
    /// silence, and dropped.
    pub(crate) fn open(&self, who: &str, frame: &[u8], video: bool, injected: &[u8]) -> Option<Vec<u8>> {
        if !injected.is_empty() && frame.ends_with(injected) {
            return None;
        }
        let (sealed, &[length, index]) = frame.split_last_chunk::<2>()?;
        if usize::from(length) != NONCE_LEN {
            return None;
        }
        open(self.theirs.get(who)?.get(&index)?, sealed, video)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::new_media_key;

    #[test]
    fn frames_survive_the_way() {
        let (one, two) = (new_media_key().unwrap(), new_media_key().unwrap());
        let (a, b) = (Cipher::direct(&one, &two).unwrap(), Cipher::direct(&two, &one).unwrap());
        for (frame, video, readable) in [
            (&b"\xfcsound"[..], false, 1),
            (b"\x10\x02\x00key picture", true, 10),
            (b"\x11\x02\x00next picture", true, 3),
        ] {
            let sealed = a.seal(frame, video).unwrap();
            assert_eq!(sealed.len(), frame.len() + 16 + 12 + 1);
            assert_eq!(sealed[..readable], frame[..readable]);
            assert_ne!(sealed[readable..frame.len()], frame[readable..]);
            assert_eq!(b.open(&sealed, video).unwrap(), frame);
            assert_eq!(a.open(&sealed, video), None);
            let mut changed = sealed;
            changed[0] ^= 2;
            assert_eq!(b.open(&changed, video), None);
        }
        // Without keys nothing goes out, and nothing comes in.
        assert_eq!(Cipher::default().seal(b"abc", false), None);
        assert_eq!(b.open(b"\xfcreadable sound that is long enough", false), None);
    }

    #[test]
    fn a_media_server_forwards_what_it_cannot_read() {
        let key = new_media_key().unwrap();
        let (mut a, mut b) = (Ring::default(), Ring::default());
        assert_eq!(a.seal(b"abc", false), None);
        a.set_ours(&key, 17).unwrap();
        b.set("a~1", &key, 17).unwrap();
        let sealed = a.seal(b"\xfcsound", false).unwrap();
        assert_eq!(sealed[sealed.len() - 2..], [12, 1]);
        assert_eq!(b.open("a~1", &sealed, false, b"").unwrap(), b"\xfcsound");
        assert_eq!(b.open("c~1", &sealed, false, b""), None);
        assert_eq!(b.open("a~1", b"\xf8\xff\xfeserver", false, b"server"), None);
    }
}
