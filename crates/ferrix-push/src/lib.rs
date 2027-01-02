//! Messages that reach a device while Ferrix is not connected.
//!
//! The server sends them through a push service, as a browser would get them
//! (`draft/webpush`). They are encrypted for this device alone (RFC 8291), so
//! the push service learns that there is something, and not what.

#[cfg(target_os = "android")]
mod android;
mod shelf;

use aws_lc_rs::aead::{AES_128_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use aws_lc_rs::agreement::{self, ECDH_P256, PrivateKey, UnparsedPublicKey};
use aws_lc_rs::encoding::{AsBigEndian, EcPrivateKeyBin};
use aws_lc_rs::hmac;
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use ferrix_irc::{Message, format};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

pub use shelf::{Entry, Shelf};

/// The largest body a push service has to take (RFC 8030).
const MAX_BODY: usize = 4096;
/// Salt, size of a record, and length of the key that follows.
const HEADER: usize = 16 + 4 + 1;
const POINT: usize = 65;
const TAG: usize = 16;

/// Why a push cannot be read, or why there are no keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum PushError {
    #[error("the keys do not work")]
    Keys,
    #[error("the push has a wrong form")]
    Form,
    #[error("the push is not for these keys")]
    NotForMe,
}

/// The keys of one subscription: whoever has them can read what is pushed.
#[derive(Clone, Serialize, Deserialize)]
pub struct Keys {
    private: Zeroizing<String>,
    auth: Zeroizing<String>,
}

impl std::fmt::Debug for Keys {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Keys(…)")
    }
}

impl Keys {
    /// New ones.
    ///
    /// # Errors
    ///
    /// The system has no randomness.
    pub fn make() -> Result<Self, PushError> {
        let private = PrivateKey::generate(&ECDH_P256).map_err(|_| PushError::Keys)?;
        let bytes: EcPrivateKeyBin<'_> = private.as_be_bytes().map_err(|_| PushError::Keys)?;
        let mut auth = Zeroizing::new([0; 16]);
        aws_lc_rs::rand::fill(&mut *auth).map_err(|_| PushError::Keys)?;
        Ok(Self {
            private: URL_SAFE_NO_PAD.encode(bytes.as_ref()).into(),
            auth: URL_SAFE_NO_PAD.encode(*auth).into(),
        })
    }

    fn private(&self) -> Result<PrivateKey, PushError> {
        let bytes = URL_SAFE_NO_PAD.decode(&*self.private).map_err(|_| PushError::Keys)?;
        PrivateKey::from_private_key(&ECDH_P256, &Zeroizing::new(bytes)).map_err(|_| PushError::Keys)
    }

    /// What the server has to know: `p256dh=…;auth=…`.
    ///
    /// # Errors
    ///
    /// The keys were damaged.
    pub fn public(&self) -> Result<String, PushError> {
        let public = self.private()?.compute_public_key().map_err(|_| PushError::Keys)?;
        Ok(format!("p256dh={};auth={}", URL_SAFE_NO_PAD.encode(public.as_ref()), &*self.auth))
    }

    /// Decrypts the body of a push (RFC 8291, with one record as RFC 8188
    /// describes it).
    ///
    /// # Errors
    ///
    /// The body is cut short, or for somebody else.
    pub fn open(&self, body: &[u8]) -> Result<String, PushError> {
        if body.len() > MAX_BODY {
            return Err(PushError::Form);
        }
        let (head, rest) = body.split_at_checked(HEADER).ok_or(PushError::Form)?;
        let (salt, length) = (&head[..16], usize::from(head[20]));
        let (theirs, record) = rest.split_at_checked(length).ok_or(PushError::Form)?;
        if length != POINT || record.len() <= TAG {
            return Err(PushError::Form);
        }
        let private = self.private()?;
        let mine = private.compute_public_key().map_err(|_| PushError::Keys)?;
        let auth = URL_SAFE_NO_PAD.decode(&*self.auth).map_err(|_| PushError::Keys)?;
        let peer = UnparsedPublicKey::new(&ECDH_P256, theirs);
        let first =
            agreement::agree(&private, peer, PushError::NotForMe, |secret| Ok(mac(&auth, &[secret])))?;
        let input = mac(first.as_ref(), &[b"WebPush: info\0", mine.as_ref(), theirs, &[1]]);
        let second = mac(salt, &[input.as_ref()]);
        let key = mac(second.as_ref(), &[b"Content-Encoding: aes128gcm\0", &[1]]);
        let nonce = mac(second.as_ref(), &[b"Content-Encoding: nonce\0", &[1]]);

        let key = UnboundKey::new(&AES_128_GCM, &key.as_ref()[..16]).map_err(|_| PushError::Keys)?;
        let nonce = Nonce::try_assume_unique_for_key(&nonce.as_ref()[..12]).map_err(|_| PushError::Keys)?;
        let mut record = record.to_vec();
        let text = LessSafeKey::new(key)
            .open_in_place(nonce, Aad::empty(), &mut record)
            .map_err(|_| PushError::NotForMe)?;
        // After the text comes a 2, and then any number of zeros.
        let end = text.iter().rposition(|&byte| byte != 0).ok_or(PushError::Form)?;
        if text[end] != 2 {
            return Err(PushError::Form);
        }
        Ok(String::from_utf8_lossy(&text[..end]).into_owned())
    }
}

fn mac(key: &[u8], parts: &[&[u8]]) -> hmac::Tag {
    let mut context = hmac::Context::with_key(&hmac::Key::new(hmac::HMAC_SHA256, key));
    parts.iter().for_each(|part| context.update(part));
    context.sign()
}

/// What a push tells.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct News {
    /// Who wrote.
    pub nick: String,
    /// Where: a channel, or nothing for a direct message.
    pub channel: Option<String>,
    /// Without colors, and only one line.
    pub text: String,
}

/// Reads the line of IRC in a push. Other lines than messages are nothing to
/// tell about.
#[must_use]
pub fn read(line: &str) -> Option<News> {
    let message = Message::parse(line.trim_end_matches(['\r', '\n']).as_bytes()).ok()?;
    let nick = format::clean(message.nick());
    if message.command != "PRIVMSG" || nick.is_empty() {
        return None;
    }
    let target = message.param(0);
    let action = message.last().strip_prefix("\u{1}ACTION ").map(|text| text.trim_end_matches('\u{1}'));
    let text = format::to_plain(action.unwrap_or(message.last()));
    let text: String = text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(300).collect();
    Some(News {
        channel: target.starts_with(['#', '&', '+', '!']).then(|| format::clean(target)),
        text: if action.is_some() { format!("{nick} {text}") } else { text },
        nick,
    })
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn decoded(text: &str) -> Vec<u8> {
        URL_SAFE_NO_PAD.decode(text).unwrap()
    }

    /// The example in appendix A of RFC 8291.
    fn example() -> (Keys, Vec<u8>) {
        let keys = Keys {
            private: "q1dXpw3UpT5VOmu_cf_v6ih07Aems3njxI-JWgLcM94".to_owned().into(),
            auth: "BTBZMqHH6r4Tts7J_aSIgg".to_owned().into(),
        };
        let body = "DGv6ra1nlYgDCS1FRnbzlwAAEABBBP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIg\
                    Dll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A_yl95bQpu6cVPTpK4Mqgkf1CXztLVBSt2Ks3oZ\
                    wbuwXPXLWyouBWLVWGNWQexSgSxsj_Qulcy4a-fN";
        (keys, decoded(body))
    }

    #[test]
    fn reads_the_example_of_the_standard() {
        let (keys, body) = example();
        assert_eq!(keys.open(&body).unwrap(), "When I grow up, I want to be a watermelon");
        assert_eq!(
            keys.public().unwrap(),
            "p256dh=BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4;\
             auth=BTBZMqHH6r4Tts7J_aSIgg"
        );
    }

    #[test]
    fn what_is_changed_or_for_others_is_refused() {
        let (keys, body) = example();
        for at in [0, 30, 90, body.len() - 1] {
            let mut body = body.clone();
            body[at] ^= 1;
            assert!(keys.open(&body).is_err(), "{at}");
        }
        assert_eq!(Keys::make().unwrap().open(&body), Err(PushError::NotForMe));
        assert_eq!(keys.open(&body[..50]), Err(PushError::Form));
        assert_eq!(keys.open(&[]), Err(PushError::Form));
    }

    #[test]
    fn says_who_wrote_what_and_where() {
        let news = read("@msgid=1 :bob!b@host PRIVMSG alice :hello \u{2}there\u{2}\r\n").unwrap();
        assert_eq!((news.nick.as_str(), news.channel, news.text.as_str()), ("bob", None, "hello there"));
        let news = read(":bob!b@host PRIVMSG #ferrix :\u{1}ACTION waves at alice\u{1}").unwrap();
        assert_eq!(news.channel.as_deref(), Some("#ferrix"));
        assert_eq!(news.text, "bob waves at alice");
        assert_eq!(read(":bob!b@host JOIN #ferrix"), None);
        assert_eq!(read(""), None);
    }

    proptest! {
        #[test]
        fn nothing_makes_it_stop(body in prop::collection::vec(any::<u8>(), 0..300), line in ".{0,200}") {
            let (keys, _) = example();
            let _ = keys.open(&body);
            let _ = read(&line);
        }
    }
}
