//! What encrypted messages look like on the wire. The documentation of
//! ferrixd specifies all of it (`docs/internals/message-encryption.md`).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::identity::{decode, encode};

/// The tag with the ciphertext of a message: `1:<base64url>`.
pub const MESSAGE_TAG: &str = "+ferrix.chat/e2ee";
/// A piece of a long upload to the server, and of a long answer.
pub const UPLOAD_TAG: &str = "+ferrix.chat/data";
pub const DATA_TAG: &str = "ferrix.chat/data";
/// What clients show that do not know the tag.
pub const FALLBACK_TEXT: &str = "[Encrypted message: this client cannot show it]";
/// The most characters in the value of a tag.
const MAX_VALUE: usize = 4000;
/// Bytes of text in one message: with everything around it, it stays below
/// [`MAX_VALUE`].
const MAX_TEXT: usize = 2300;
/// Texts are filled up to a multiple of this many bytes.
const PAD: usize = 160;

/// The conversation a message belongs to: a channel, or the two accounts of a
/// direct one, in order. All names are folded.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Place {
    Channel(String),
    Direct([String; 2]),
}

impl Place {
    #[must_use]
    pub fn direct(a: &str, b: &str) -> Self {
        let (first, second) = if a < b { (a, b) } else { (b, a) };
        Self::Direct([first.to_owned(), second.to_owned()])
    }

    /// The place as a key of a database.
    #[must_use]
    pub fn key(&self) -> String {
        match self {
            Self::Channel(name) => name.clone(),
            Self::Direct([a, b]) => format!("@{a},{b}"),
        }
    }
}

/// What is inside an encrypted message or reaction.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Content {
    /// Where it was said, so that a server cannot move it elsewhere.
    pub to: Place,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// Whether it is a `/me`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub action: bool,
    /// The message it answers, or that a reaction belongs to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply: Option<String>,
    /// The length and the waveform of a voice message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub react: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unreact: Option<String>,
}

impl Content {
    #[must_use]
    pub const fn new(to: Place) -> Self {
        Self { to, text: None, action: false, reply: None, voice: None, react: None, unreact: None }
    }

    /// The bytes to encrypt. Spaces at the end, which JSON ignores, hide the
    /// exact length.
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let mut out = serde_json::to_vec(self).unwrap_or_default();
        out.resize((out.len() + 1).div_ceil(PAD) * PAD, b' ');
        out
    }

    #[must_use]
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        let it: Self = serde_json::from_slice(bytes).ok()?;
        let filled = |text: &Option<String>| text.as_ref().is_some_and(|text| !text.is_empty());
        let empty = matches!(&it.to, Place::Channel(name) if name.is_empty());
        (!empty && (it.text.is_some() || filled(&it.react) || filled(&it.unreact))).then_some(it)
    }
}

/// A key somebody was seen with, and whether the person compared it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pin {
    pub key: String,
    #[serde(default)]
    pub verified: bool,
    #[serde(default)]
    pub at: i64,
}

/// What the devices of an account tell each other.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Shared {
    pub(crate) pins: BTreeMap<String, Pin>,
    /// The names the person gave to devices.
    pub(crate) names: BTreeMap<String, String>,
    /// Encrypted conversations.
    pub(crate) places: BTreeMap<String, bool>,
}

/// A message between devices that is never shown.
#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "note", rename_all = "lowercase")]
pub(crate) enum Note {
    Approve {
        key: String,
        mac: String,
        sync: Shared,
    },
    Sync {
        sync: Shared,
    },
    /// The sender cannot read this group; its owner is to start a new one.
    Renew {
        group: String,
    },
}

impl Note {
    pub(crate) fn encode(&self) -> zeroize::Zeroizing<Vec<u8>> {
        zeroize::Zeroizing::new(serde_json::to_vec(self).unwrap_or_default())
    }
}

/// The value of the tag for an MLS message, if it is not too long.
pub(crate) fn tag_value(message: &[u8]) -> Option<String> {
    Some(format!("1:{}", encode(message))).filter(|value| value.len() <= MAX_VALUE)
}

/// The MLS message in such a value. Nothing for another version or garbage.
pub(crate) fn from_tag_value(value: &str) -> Option<Vec<u8>> {
    decode(value.strip_prefix("1:")?).filter(|bytes| !bytes.is_empty())
}

/// What goes to a mailbox: a Welcome, and maybe a first message in the group
/// that it opens.
pub(crate) fn encode_letter(welcome: &[u8], message: Option<&[u8]>) -> String {
    let len = u32::try_from(welcome.len()).unwrap_or(u32::MAX).to_be_bytes();
    encode(&[&[1], &len[..], welcome, message.unwrap_or_default()].concat())
}

pub(crate) struct Letter {
    pub(crate) welcome: Vec<u8>,
    pub(crate) message: Option<Vec<u8>>,
}

pub(crate) fn decode_letter(text: &str) -> Option<Letter> {
    let bytes = decode(text)?;
    let (&[1, a, b, c, d], rest) = bytes.split_first_chunk::<5>()? else { return None };
    let (welcome, message) = rest.split_at_checked(u32::from_be_bytes([a, b, c, d]) as usize)?;
    let message = (!message.is_empty()).then(|| message.to_vec());
    Some(Letter { welcome: welcome.to_vec(), message })
}

/// Bytes that a text takes in JSON.
fn cost(text: &str) -> usize {
    serde_json::to_string(text).map_or(0, |json| json.len() - 2)
}

/// Cuts a text into pieces that fit into one message each, at line breaks or
/// spaces where there are any. One after the other, they are the text again.
#[must_use]
pub fn cut_text(text: &str) -> Vec<&str> {
    let mut pieces = Vec::new();
    let mut rest = text;
    while cost(rest) > MAX_TEXT {
        let (mut end, mut size) = (0, 0);
        for (at, c) in rest.char_indices() {
            size += cost(c.encode_utf8(&mut [0; 4]));
            if size > MAX_TEXT {
                break;
            }
            end = at + c.len_utf8();
        }
        // Not after the first few words only.
        let gap = rest[..end].rfind(['\n', ' ']).map(|at| at + 1).filter(|&at| at > end / 2);
        let (head, tail) = rest.split_at(gap.unwrap_or(end));
        pieces.push(head);
        rest = tail;
    }
    if !rest.is_empty() || pieces.is_empty() {
        pieces.push(rest);
    }
    pieces
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    proptest! {
        /// Somebody with the keys can still send anything.
        #[test]
        fn any_content_is_read_or_refused(bytes in prop::collection::vec(any::<u8>(), 0..300), text in "[{}\\[\\]\":,a-z0-9]{0,80}") {
            let _ = (Content::decode(&bytes), Content::decode(text.as_bytes()));
        }

        #[test]
        fn a_text_in_pieces_is_whole(text in "[a-z\u{e4}\u{1f600}\n\" ]{0,3000}") {
            prop_assert_eq!(cut_text(&text).concat(), text);
        }
    }
}
