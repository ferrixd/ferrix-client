use std::sync::Arc;

use rusqlite::Row;

/// What a line in a conversation is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum MessageKind {
    #[default]
    Text,
    Notice,
    /// `/me`.
    Action,
    /// Somebody called a command of a bot; the text is what they typed.
    Call,
    /// Something that happened. Never saved.
    Event(EventKind),
}

/// What happened in a conversation. The words for it are up to the interface.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventKind {
    /// `nick` came.
    Join,
    /// `nick` left the channel; the text is the reason.
    Part,
    /// `nick` left the network; the text is the reason.
    Quit,
    /// `nick` removed somebody; the text says whom, and why in brackets.
    Kick,
    /// `nick` is called as the text says from now on.
    Nick,
    /// `nick` changed the topic to the text.
    Topic,
    /// `nick` changed the modes in the text.
    Mode,
    /// `nick` renamed the channel to the text.
    Rename,
    /// A text of the server.
    Info,
    /// Somebody invited somebody else.
    Invite,
    /// A message of the operators to everybody.
    Wallops,
    /// Stands for the work of a bot that nobody seems to have asked for.
    Work,
}

impl MessageKind {
    pub(crate) const fn to_number(self) -> i64 {
        match self {
            Self::Text => 0,
            Self::Notice => 1,
            Self::Action => 2,
            Self::Event(_) => 3,
            Self::Call => 4,
        }
    }

    pub(crate) const fn from_number(number: i64) -> Self {
        match number {
            1 => Self::Notice,
            2 => Self::Action,
            4 => Self::Call,
            _ => Self::Text,
        }
    }
}

/// What is known about the way of an own message.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Delivery {
    /// The server has it. Messages of others always have this state.
    #[default]
    Confirmed,
    /// It is on its way.
    Sending,
    /// It was sent, and the server is one that does not confirm messages.
    Sent,
    /// The connection was lost before the server answered. It is never sent
    /// again without being asked: it may have arrived.
    Unknown,
    /// The server refused it, for this reason.
    Failed(String),
    /// It waits for a connection, and is sent by itself then.
    Queued,
    /// It was not sent, mostly because it could not be encrypted. The code
    /// says why; sometimes it is about somebody.
    Unsealed { code: &'static str, who: String },
}

impl Delivery {
    /// Whether the message may be tried again, or taken away.
    #[must_use]
    pub const fn is_lost(&self) -> bool {
        matches!(self, Self::Unknown | Self::Failed(_) | Self::Unsealed { .. } | Self::Queued)
    }

    /// Whether the message is still on this side of the connection, or on its
    /// way. It has no place among the others yet.
    #[must_use]
    pub const fn is_waiting(&self) -> bool {
        matches!(self, Self::Sending | Self::Queued)
    }

    /// Whether the server has the message, as far as that can be known.
    #[must_use]
    pub const fn is_done(&self) -> bool {
        matches!(self, Self::Confirmed | Self::Sent)
    }
}

/// One emoji below a message, and who chose it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reaction {
    pub emoji: String,
    pub nicks: Vec<String>,
}

/// What the server found out about a link in a message.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Preview {
    pub title: String,
    pub snippet: String,
    /// The address of a picture, or empty.
    pub image: String,
}

/// How an encrypted message was read, or why it could not be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Seal {
    /// It is being decrypted.
    Waiting,
    /// Read; the person compared the key of the sender.
    Verified,
    /// Read, with the key that was always seen for the sender.
    Known,
    /// Read, but the sender had another key before.
    Changed,
    /// The key for it is missing. It may still come.
    Unknown,
    /// It is not from who sent it, or not for this conversation.
    Foreign,
    /// It was seen before as another message.
    Replay,
    Broken,
}

/// What is known about an encrypted message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sealed {
    pub seal: Seal,
    /// The ciphertext, as long as it could not be read.
    pub value: String,
}

impl Seal {
    #[must_use]
    pub const fn is_open(self) -> bool {
        matches!(self, Self::Verified | Self::Known | Self::Changed)
    }
}

pub(crate) fn seal_to_number(sealed: Option<&Sealed>) -> i64 {
    match sealed.map(|sealed| sealed.seal) {
        None => 0,
        Some(Seal::Verified) => 1,
        Some(Seal::Known) => 2,
        Some(Seal::Changed) => 3,
        Some(Seal::Waiting | Seal::Unknown) => 4,
        Some(Seal::Foreign) => 5,
        Some(Seal::Replay) => 6,
        Some(Seal::Broken) => 7,
    }
}

const fn seal_from_number(number: i64) -> Option<Seal> {
    Some(match number {
        0 => return None,
        1 => Seal::Verified,
        2 => Seal::Known,
        3 => Seal::Changed,
        4 => Seal::Unknown,
        5 => Seal::Foreign,
        6 => Seal::Replay,
        _ => Seal::Broken,
    })
}

/// A line in a conversation.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ChatMessage {
    /// The id in the local database.
    pub id: i64,
    /// The id the server gave.
    pub msgid: Option<String>,
    /// Milliseconds since 1970.
    pub time: i64,
    pub nick: String,
    pub account: Option<String>,
    pub kind: MessageKind,
    /// With IRC formatting; lines are separated by line feeds.
    pub text: String,
    /// The `msgid` of the message it answers.
    pub reply_to: Option<String>,
    pub own: bool,
    pub bot: bool,
    /// A voice message: its length and waveform as the sender wrote them.
    pub voice: Option<String>,
    /// Whether it came encrypted, and how that went.
    pub sealed: Option<Arc<Sealed>>,
    /// Only this person sees it. Not saved.
    pub aside: bool,
    pub preview: Option<Arc<Preview>>,
    pub delivery: Delivery,
    pub reactions: Vec<Reaction>,
    pub bookmark: Option<Bookmark>,
}

/// A message that the person wants to find again.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Bookmark {
    /// When to remind them of it, in milliseconds.
    pub remind: Option<i64>,
}

impl ChatMessage {
    /// Adds a reaction; returns whether it is new.
    pub fn react(&mut self, emoji: &str, nick: &str) -> bool {
        if let Some(reaction) = self.reactions.iter_mut().find(|r| r.emoji == emoji) {
            if reaction.nicks.iter().any(|n| n == nick) {
                return false;
            }
            reaction.nicks.push(nick.to_owned());
        } else {
            self.reactions.push(Reaction { emoji: emoji.to_owned(), nicks: vec![nick.to_owned()] });
        }
        true
    }

    /// Takes a reaction back; returns whether there was one.
    pub fn unreact(&mut self, emoji: &str, nick: &str) -> bool {
        let Some(at) = self.reactions.iter().position(|r| r.emoji == emoji) else {
            return false;
        };
        let nicks = &mut self.reactions[at].nicks;
        let before = nicks.len();
        nicks.retain(|n| n != nick);
        let removed = nicks.len() < before;
        if nicks.is_empty() {
            self.reactions.remove(at);
        }
        removed
    }
}

pub(crate) const COLUMNS: &str = "m.id, m.msgid, m.time, m.nick, m.account, m.kind, m.text, m.reply_to, m.own, m.bot, m.voice, \
     m.sealed, m.seal, EXISTS (SELECT 1 FROM bookmarks WHERE message = m.id), \
     (SELECT remind FROM bookmarks WHERE message = m.id)";

/// How many there are of them.
pub(crate) const COLUMN_COUNT: usize = 15;

pub(crate) fn from_row(row: &Row<'_>) -> rusqlite::Result<ChatMessage> {
    Ok(ChatMessage {
        id: row.get(0)?,
        msgid: row.get(1)?,
        time: row.get(2)?,
        nick: row.get(3)?,
        account: row.get(4)?,
        kind: MessageKind::from_number(row.get(5)?),
        text: row.get(6)?,
        reply_to: row.get(7)?,
        own: row.get(8)?,
        bot: row.get(9)?,
        voice: row.get(10)?,
        sealed: match seal_from_number(row.get(12)?) {
            Some(seal) => {
                let value = row.get::<_, Option<String>>(11)?.unwrap_or_default();
                Some(Arc::new(Sealed { seal, value }))
            }
            None => None,
        },
        bookmark: if row.get(13)? { Some(Bookmark { remind: row.get(14)? }) } else { None },
        ..ChatMessage::default()
    })
}
