//! The keys of one call.
//!
//! Every participant makes new ones for each call: one for ECDH with P-384 and
//! one for ML-KEM-1024. What it announces is the point of the first and a
//! commitment to the second. Each pair agrees on a secret from both, so it
//! holds as long as one of them does.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use aws_lc_rs::aead::{AES_256_GCM, Aad, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};
use aws_lc_rs::agreement::{ECDH_P384, PrivateKey, UnparsedPublicKey, agree};
use aws_lc_rs::hkdf::{HKDF_SHA256, KeyType, Prk, Salt};
use aws_lc_rs::kem::{Ciphertext, DecapsulationKey, EncapsulationKey, ML_KEM_1024};
use aws_lc_rs::{digest, rand};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

/// The uncompressed point.
const POINT: usize = 97;
/// How much of the hash of the ML-KEM key is announced.
const COMMITMENT: usize = 16;

/// How long a pair waits for the ML-KEM messages of the other side.
pub(crate) const PATIENCE: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub(crate) enum KeyError {
    #[error("no key could be made")]
    Crypto,
    /// What came does not belong to the announced key.
    #[error("the key is not the announced one")]
    Foreign,
}

impl From<aws_lc_rs::error::Unspecified> for KeyError {
    fn from(_: aws_lc_rs::error::Unspecified) -> Self {
        Self::Crypto
    }
}

/// A key for media.
pub(crate) type MediaKey = Zeroizing<[u8; 32]>;

/// A new key for media.
pub(crate) fn new_media_key() -> Result<MediaKey, KeyError> {
    let mut key = Zeroizing::new([0; 32]);
    rand::fill(key.as_mut())?;
    Ok(key)
}

/// The ML-KEM half of an agreement.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Kem {
    /// The key to encapsulate to.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) ek: Option<String>,
    /// A secret for the one who gets this.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) ct: Option<String>,
}

/// A media key for one participant of a call with a media server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Wrapped {
    pub(crate) from: String,
    pub(crate) to: String,
    pub(crate) idx: u8,
    pub(crate) iv: String,
    pub(crate) ct: String,
}

/// Whether this can be a public key.
pub(crate) fn is_key(text: &str) -> bool {
    (1..=200).contains(&text.len())
        && text.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
}

/// The number that is the same for everybody in the call, if nobody swapped a
/// key on the way.
pub(crate) fn safety_code<'a>(keys: impl IntoIterator<Item = &'a str>) -> String {
    let mut keys: Vec<&str> = keys.into_iter().collect();
    keys.sort_unstable();
    keys.dedup();
    let digest = digest::digest(&digest::SHA256, keys.join("\n").as_bytes());
    let groups = digest.as_ref().as_chunks::<5>().0.iter().map(|group| {
        let number = group.iter().fold(0_u64, |number, &byte| number * 256 + u64::from(byte));
        format!("{:05}", number % 100_000)
    });
    groups.collect::<Vec<_>>().join(" ")
}

#[derive(Default)]
struct Peer {
    /// What was encapsulated for them, and the ciphertext until it is sent.
    to_them: Option<Zeroizing<Vec<u8>>>,
    ct: Option<String>,
    key_sent: bool,
    to_us: Option<Zeroizing<Vec<u8>>>,
    since: Option<Instant>,
    secret: Option<Zeroizing<Vec<u8>>>,
}

/// The keys of one call, and what is agreed with each other party. A party is
/// named by the key it announced.
pub(crate) struct CallKeys {
    /// The call they belong to. Joining a channel call tells it later.
    pub(crate) id: String,
    ecdh: PrivateKey,
    kem: DecapsulationKey,
    kem_public: Vec<u8>,
    /// What is announced.
    pub(crate) public: String,
    peers: HashMap<String, Peer>,
}

impl std::fmt::Debug for CallKeys {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CallKeys").field("id", &self.id).field("public", &self.public).finish_non_exhaustive()
    }
}

struct Length(usize);

impl KeyType for Length {
    fn len(&self) -> usize {
        self.0
    }
}

pub(crate) fn expand(prk: &Prk, info: &[u8]) -> Result<MediaKey, KeyError> {
    let mut key = Zeroizing::new([0; 32]);
    prk.expand(&[info], Length(32))?.fill(key.as_mut())?;
    Ok(key)
}

impl CallKeys {
    pub(crate) fn new(id: &str) -> Result<Self, KeyError> {
        let ecdh = PrivateKey::generate(&ECDH_P384)?;
        let kem = DecapsulationKey::generate(&ML_KEM_1024)?;
        let kem_public = kem.encapsulation_key()?.key_bytes()?.as_ref().to_vec();
        let mut public = ecdh.compute_public_key()?.as_ref().to_vec();
        public.extend_from_slice(&commitment(&kem_public));
        Ok(Self {
            id: id.to_owned(),
            ecdh,
            kem,
            kem_public,
            public: URL_SAFE_NO_PAD.encode(public),
            peers: HashMap::new(),
        })
    }

    /// The ML-KEM key for an offer.
    pub(crate) fn ek(&self) -> String {
        URL_SAFE_NO_PAD.encode(&self.kem_public)
    }

    fn peer(&mut self, peer: &str) -> &mut Peer {
        self.peers.entry(peer.to_owned()).or_default()
    }

    /// The offer had our ML-KEM key already.
    pub(crate) fn sent_key(&mut self, peer: &str) {
        self.peer(peer).key_sent = true;
    }

    /// What this party still has to get, once.
    pub(crate) fn outbox(&mut self, peer: &str) -> Option<Kem> {
        let ek = self.ek();
        let state = self.peer(peer);
        state.since.get_or_insert_with(Instant::now);
        let ek = (!std::mem::replace(&mut state.key_sent, true)).then_some(ek);
        let out = Kem { ek, ct: state.ct.take() };
        (out != Kem::default()).then_some(out)
    }

    /// Takes the message of a party. Returns what it has to get back.
    pub(crate) fn receive(&mut self, peer: &str, message: &Kem) -> Result<Option<Kem>, KeyError> {
        if let Some(ek) = &message.ek
            && self.peer(peer).to_them.is_none()
        {
            let ek = URL_SAFE_NO_PAD.decode(ek).map_err(|_| KeyError::Foreign)?;
            let announced = URL_SAFE_NO_PAD.decode(peer).map_err(|_| KeyError::Foreign)?;
            if announced.len() != POINT + COMMITMENT || announced[POINT..] != commitment(&ek) {
                return Err(KeyError::Foreign);
            }
            let key = EncapsulationKey::new(&ML_KEM_1024, &ek).map_err(|_| KeyError::Foreign)?;
            let (ct, secret) = key.encapsulate()?;
            let state = self.peer(peer);
            state.to_them = Some(Zeroizing::new(secret.as_ref().to_vec()));
            state.ct = Some(URL_SAFE_NO_PAD.encode(ct.as_ref()));
        }
        if let Some(ct) = &message.ct
            && self.peer(peer).to_us.is_none()
        {
            let ct = URL_SAFE_NO_PAD.decode(ct).map_err(|_| KeyError::Foreign)?;
            let secret =
                self.kem.decapsulate(Ciphertext::from(ct.as_slice())).map_err(|_| KeyError::Foreign)?;
            self.peer(peer).to_us = Some(Zeroizing::new(secret.as_ref().to_vec()));
        }
        Ok(self.outbox(peer))
    }

    /// Whether both sides have everything.
    pub(crate) fn ready(&self, peer: &str) -> bool {
        self.peers.get(peer).is_some_and(|state| state.to_them.is_some() && state.to_us.is_some())
    }

    /// Whether this party has not answered for too long.
    pub(crate) fn late(&self, peer: &str, now: Instant) -> bool {
        !self.ready(peer)
            && self
                .peers
                .get(peer)
                .and_then(|state| state.since)
                .is_some_and(|since| now.saturating_duration_since(since) > PATIENCE)
    }

    /// What is derived from everything that was agreed with this party.
    fn prk(&mut self, peer: &str) -> Result<Prk, KeyError> {
        if !self.ready(peer) {
            return Err(KeyError::Crypto);
        }
        let ours_first = self.public.as_str() < peer;
        if self.peers.get(peer).is_some_and(|state| state.secret.is_none()) {
            let announced = URL_SAFE_NO_PAD.decode(peer).map_err(|_| KeyError::Foreign)?;
            let point = announced.get(..POINT).ok_or(KeyError::Foreign)?;
            let theirs = UnparsedPublicKey::new(&ECDH_P384, point);
            let mut secret =
                agree(&self.ecdh, theirs, KeyError::Foreign, |ecdh| Ok(Zeroizing::new(ecdh.to_vec())))?;
            let state = self.peer(peer);
            if let (Some(to_us), Some(to_them)) = (&state.to_us, &state.to_them) {
                // First the secret for the holder of the smaller key, so that
                // both sides come to the same order.
                let (first, second) = if ours_first { (to_us, to_them) } else { (to_them, to_us) };
                secret.extend_from_slice(first);
                secret.extend_from_slice(second);
            }
            state.secret = Some(secret);
        }
        let salt = if ours_first { [&self.public, peer] } else { [peer, &self.public] }.join(".");
        let secret = self.peers.get(peer).and_then(|state| state.secret.as_ref()).ok_or(KeyError::Crypto)?;
        Ok(Salt::new(HKDF_SHA256, salt.as_bytes()).extract(secret))
    }

    /// The keys of a direct connection: what we send with, and what they do.
    pub(crate) fn link(&mut self, peer: &str) -> Result<(MediaKey, MediaKey), KeyError> {
        let prk = self.prk(peer)?;
        let key = |from: &str| expand(&prk, format!("ferrix.chat/call-media|{from}|{}", self.id).as_bytes());
        Ok((key(&self.public)?, key(peer)?))
    }

    fn wrapping(&mut self, peer: &str) -> Result<LessSafeKey, KeyError> {
        let info = format!("ferrix.chat/call-key|{}", self.id);
        let key = expand(&self.prk(peer)?, info.as_bytes())?;
        Ok(LessSafeKey::new(UnboundKey::new(&AES_256_GCM, key.as_ref())?))
    }

    /// Our media key for one other participant.
    pub(crate) fn wrap(
        &mut self,
        peer: &str,
        from: &str,
        to: &str,
        idx: u8,
        key: &MediaKey,
    ) -> Result<Wrapped, KeyError> {
        let mut iv = [0; NONCE_LEN];
        rand::fill(&mut iv)?;
        let aad = format!("{}|{from}|{to}|{idx}", self.id);
        let mut data = key.to_vec();
        self.wrapping(peer)?.seal_in_place_append_tag(
            Nonce::assume_unique_for_key(iv),
            Aad::from(aad.as_bytes()),
            &mut data,
        )?;
        Ok(Wrapped {
            from: from.to_owned(),
            to: to.to_owned(),
            idx,
            iv: URL_SAFE_NO_PAD.encode(iv),
            ct: URL_SAFE_NO_PAD.encode(data),
        })
    }

    /// The media key of another participant.
    pub(crate) fn unwrap(&mut self, peer: &str, wrapped: &Wrapped) -> Result<MediaKey, KeyError> {
        let decode = |text: &str| URL_SAFE_NO_PAD.decode(text).map_err(|_| KeyError::Foreign);
        let iv: [u8; NONCE_LEN] = decode(&wrapped.iv)?.try_into().map_err(|_| KeyError::Foreign)?;
        let mut data = decode(&wrapped.ct)?;
        let aad = format!("{}|{}|{}|{}", self.id, wrapped.from, wrapped.to, wrapped.idx);
        let key = self
            .wrapping(peer)?
            .open_in_place(Nonce::assume_unique_for_key(iv), Aad::from(aad.as_bytes()), &mut data)
            .map_err(|_| KeyError::Foreign)?;
        Ok(Zeroizing::new((&*key).try_into().map_err(|_| KeyError::Foreign)?))
    }
}

fn commitment(ek: &[u8]) -> [u8; COMMITMENT] {
    let mut short = [0; COMMITMENT];
    short.copy_from_slice(&digest::digest(&digest::SHA256, ek).as_ref()[..COMMITMENT]);
    short
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair() -> (CallKeys, CallKeys) {
        let (mut a, mut b) = (CallKeys::new("c1").unwrap(), CallKeys::new("c1").unwrap());
        let (to_a, to_b) = (a.public.clone(), b.public.clone());
        let offer = a.outbox(&to_b).unwrap();
        let answer = b.receive(&to_a, &offer).unwrap().unwrap();
        assert!(answer.ek.is_some() && answer.ct.is_some());
        assert!(!b.ready(&to_a) && b.link(&to_a).is_err());
        let last = a.receive(&to_b, &answer).unwrap().unwrap();
        assert_eq!(last.ek, None);
        assert_eq!(b.receive(&to_a, &last).unwrap(), None);
        (a, b)
    }

    #[test]
    fn both_sides_have_the_same_keys() {
        let (mut a, mut b) = pair();
        let (to_a, to_b) = (a.public.clone(), b.public.clone());
        assert_eq!(to_a.len(), 151);
        let (send, receive) = a.link(&to_b).unwrap();
        assert_eq!((receive, send.clone()), b.link(&to_a).unwrap());
        assert_ne!(send, a.link(&to_b).unwrap().1);

        let key = new_media_key().unwrap();
        let wrapped = a.wrap(&to_b, "a~1", "b~1", 3, &key).unwrap();
        assert_eq!(b.unwrap(&to_a, &wrapped).unwrap(), key);
        let moved = Wrapped { idx: 4, ..wrapped };
        assert_eq!(b.unwrap(&to_a, &moved), Err(KeyError::Foreign));
    }

    #[test]
    fn a_swapped_key_is_noticed() {
        let (mut a, b, c) =
            (CallKeys::new("c").unwrap(), CallKeys::new("c").unwrap(), CallKeys::new("c").unwrap());
        let kem = Kem { ek: Some(c.ek()), ct: None };
        assert_eq!(a.receive(&b.public, &kem), Err(KeyError::Foreign));
        assert_eq!(safety_code([&*a.public, &*b.public]), safety_code([&*b.public, &*a.public, &*a.public]));
        assert_ne!(safety_code([&*a.public, &*b.public]), safety_code([&*a.public, &*c.public]));
        assert_eq!(safety_code([&*a.public]).len(), 35);
    }
}
