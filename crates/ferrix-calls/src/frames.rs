//! The signalling of calls: `TAGMSG`s whose client tags carry a kind, the id
//! of the call and a payload. A payload is JSON in base64url, split into
//! pieces that fit into the tags.

use std::collections::HashMap;

use aws_lc_rs::rand;
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use ferrix_irc::Message;
use serde::Serialize;
use serde_json::Value;

pub(crate) const CALL: &str = "+ferrix.chat/call";
pub(crate) const ID: &str = "+ferrix.chat/call-id";
pub(crate) const REASON: &str = "+ferrix.chat/call-reason";
pub(crate) const DATA: &str = "+ferrix.chat/call-data";
pub(crate) const SEQ: &str = "+ferrix.chat/call-seq";
pub(crate) const MEDIA: &str = "+ferrix.chat/call-media";
/// A raised or lowered hand, for a whole channel.
pub(crate) const HAND: &str = "+ferrix.chat/call-hand";

/// Characters of a payload in one frame.
const CHUNK: usize = 3000;

/// The most pieces of one payload.
const MAX_CHUNKS: usize = 16;

/// Payloads that are not complete yet, at most.
const MAX_PENDING: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Offer,
    Ringing,
    Answer,
    Candidate,
    Reject,
    Hangup,
    Media,
    Key,
    Part,
}

const KINDS: &[(&str, Kind)] = &[
    ("offer", Kind::Offer),
    ("ringing", Kind::Ringing),
    ("answer", Kind::Answer),
    ("candidate", Kind::Candidate),
    ("reject", Kind::Reject),
    ("hangup", Kind::Hangup),
    ("media", Kind::Media),
    ("key", Kind::Key),
    ("part", Kind::Part),
];

impl Kind {
    fn name(self) -> &'static str {
        KINDS.iter().find(|(_, kind)| *kind == self).map_or("", |(name, _)| name)
    }
}

/// A complete frame.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Frame {
    pub(crate) kind: Kind,
    pub(crate) id: String,
    pub(crate) from: String,
    /// `audio`, `video`, or what somebody sends right now.
    pub(crate) media: String,
    pub(crate) reason: String,
    pub(crate) payload: Option<Value>,
}

/// The id for a new call.
pub(crate) fn new_id() -> String {
    let mut bytes = [0; 9];
    // (Without randomness, nothing of a call could work.)
    let _ = rand::fill(&mut bytes);
    format!("c{}", URL_SAFE_NO_PAD.encode(bytes))
}

/// The messages for one frame, or `None` if nobody would accept a payload of
/// this size.
pub(crate) fn messages(
    to: &str,
    kind: Kind,
    id: &str,
    payload: Option<&impl Serialize>,
    extra: &[(&str, &str)],
) -> Option<Vec<Message>> {
    let message = |kind: Kind| Message::new("TAGMSG", [to]).with_tag(CALL, kind.name()).with_tag(ID, id);
    let mut first = message(kind);
    for (name, value) in extra {
        first = first.with_tag(name, *value);
    }
    let Some(payload) = payload else { return Some(vec![first]) };
    let text = URL_SAFE_NO_PAD.encode(serde_json::to_vec(payload).ok()?);
    let total = text.len().div_ceil(CHUNK).max(1);
    if total > MAX_CHUNKS {
        return None;
    }
    let mut frames = Vec::with_capacity(total);
    for index in 0..total {
        // (Base64 is ASCII: every index is a border between characters.)
        let chunk = &text[index * CHUNK..((index + 1) * CHUNK).min(text.len())];
        let frame = if index == 0 { first.clone() } else { message(Kind::Part) };
        frames.push(frame.with_tag(DATA, chunk).with_tag(SEQ, format!("{}/{total}", index + 1)));
    }
    Some(frames)
}

#[derive(Debug)]
struct Pending {
    frame: Frame,
    total: usize,
    count: usize,
    text: String,
}

/// Puts the pieces of payloads together again.
#[derive(Debug, Default)]
pub(crate) struct Assembler(HashMap<(String, String), Pending>);

impl Assembler {
    /// Takes a message, and returns the frame that is complete with it.
    pub(crate) fn push(&mut self, message: &Message, from: &str) -> Option<Frame> {
        let name = message.tag(CALL)?;
        let &(_, kind) = KINDS.iter().find(|(known, _)| *known == name)?;
        let id = message.tag(ID).filter(|id| !id.is_empty())?;
        let tag = |name| message.tag(name).unwrap_or_default().to_owned();
        let seq = message.tag(SEQ).and_then(|seq| {
            let (index, total) = seq.split_once('/')?;
            Some((index.parse::<usize>().ok()?, total.parse::<usize>().ok()?))
        });
        let key = (from.to_lowercase(), id.to_owned());
        if kind == Kind::Part {
            let (index, total) = seq?;
            let pending = self.0.get_mut(&key)?;
            if index != pending.count + 1 || total != pending.total {
                return None;
            }
            pending.count += 1;
            pending.text.push_str(message.tag(DATA)?);
        } else {
            let frame = Frame {
                kind,
                id: id.to_owned(),
                from: from.to_owned(),
                media: tag(MEDIA),
                reason: tag(REASON),
                payload: None,
            };
            let (Some(data), Some((index, total))) = (message.tag(DATA), seq) else { return Some(frame) };
            if index != 1 || !(1..=MAX_CHUNKS).contains(&total) {
                return None;
            }
            if self.0.len() >= MAX_PENDING && !self.0.contains_key(&key) {
                self.0.clear();
            }
            self.0.insert(key.clone(), Pending { frame, total, count: 1, text: data.to_owned() });
        }
        if self.0.get(&key).is_some_and(|pending| pending.count < pending.total) {
            return None;
        }
        let Pending { mut frame, text, .. } = self.0.remove(&key)?;
        frame.payload = Some(serde_json::from_slice(&URL_SAFE_NO_PAD.decode(text).ok()?).ok()?);
        Some(frame)
    }

    /// Forgets everything about a call.
    pub(crate) fn forget(&mut self, id: &str) {
        self.0.retain(|(_, of), _| of != id);
    }
}

/// One of the flags in `audio=on,video=off`.
pub(crate) fn flag<'a>(flags: &'a str, name: &str) -> Option<&'a str> {
    flags.split(',').find_map(|pair| pair.strip_prefix(name)?.strip_prefix('='))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_payloads_come_together_again() {
        let payload = serde_json::json!({ "type": "offer", "sdp": "ö".repeat(4000) });
        let sent = messages("bob", Kind::Offer, "c1", Some(&payload), &[(MEDIA, "video")]).unwrap();
        assert!(sent.len() > 2);
        let mut assembler = Assembler::default();
        for message in &sent[..sent.len() - 1] {
            assert_eq!(assembler.push(message, "alice"), None);
        }
        // Somebody else cannot end it.
        assert_eq!(assembler.push(sent.last().unwrap(), "mallory"), None);
        let frame = assembler.push(sent.last().unwrap(), "Alice").unwrap();
        assert_eq!((frame.kind, frame.media.as_str()), (Kind::Offer, "video"));
        assert_eq!(frame.payload, Some(payload));

        let huge = "x".repeat(40_000);
        assert_eq!(messages("bob", Kind::Offer, "c1", Some(&huge), &[]), None);
    }

    #[test]
    fn frames_without_a_payload_are_complete() {
        let sent = messages("bob", Kind::Hangup, "c1", None::<&()>, &[(REASON, "e2ee")]).unwrap();
        let frame = Assembler::default().push(&sent[0], "alice").unwrap();
        assert_eq!((frame.kind, frame.reason.as_str(), frame.payload), (Kind::Hangup, "e2ee", None));
        assert_eq!(flag("audio=on,video=off", "video"), Some("off"));
        assert_eq!(flag("audio=on,video=off", "screen"), None);
    }
}
