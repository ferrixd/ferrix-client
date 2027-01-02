//! One conversation: its newest messages and who takes part.

use std::collections::BTreeMap;
use std::sync::Arc;

use ferrix_storage::{Arrangement, ChatMessage, Delivery, MessageKind};

/// Messages kept in memory for a conversation nobody looks at.
pub(crate) const IDLE_WINDOW: usize = 300;

/// The most messages in memory for the one that is open.
const OPEN_WINDOW: usize = 3000;

/// What kind of conversation it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum BufferKind {
    /// What the server itself says.
    Server,
    Channel,
    Direct,
}

/// Somebody in a channel.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Member {
    pub nick: String,
    /// The prefixes of the ranks, highest first, such as `@+`.
    pub prefixes: String,
    pub account: Option<String>,
    pub away: bool,
    pub bot: bool,
    /// Whether they are an operator of the server, as far as it tells.
    pub oper: bool,
    /// Tells one person from the next one with the same nickname.
    pub id: i64,
}

/// A conversation.
#[derive(Debug)]
pub struct Buffer {
    pub name: String,
    pub kind: BufferKind,
    pub topic: String,
    /// Whether messages can be sent here now.
    pub joined: bool,
    pub members: BTreeMap<String, Member>,
    /// Ordered by time. Shared with the interface, which can tell by the
    /// pointer that a message has not changed.
    pub messages: Vec<Arc<ChatMessage>>,
    /// Time of the newest message that was read.
    pub read: i64,
    /// Whether `read` is only a guess, until the server says where another
    /// device has read to.
    pub(crate) read_unknown: bool,
    pub draft: String,
    pub unread: usize,
    pub mentions: usize,
    /// Whether there is nothing older, here or on the server.
    pub complete: bool,
    /// Whether the database has nothing older than the window.
    pub(crate) store_exhausted: bool,
    /// What lets one into the channel.
    pub channel_key: Option<String>,
    /// Where the person wants it in the list.
    pub place: Arrangement,
    /// The modes that are set, by letter, or by name if they have none.
    pub(crate) modes: BTreeMap<String, String>,
    /// Whether the other person is there, if the server says so.
    pub online: Option<bool>,
    pub away: bool,
    pub(crate) names: Option<Vec<Member>>,
}

impl Buffer {
    pub(crate) fn new(name: &str, kind: BufferKind, read: i64) -> Self {
        Self {
            name: name.to_owned(),
            kind,
            topic: String::new(),
            joined: false,
            members: BTreeMap::new(),
            messages: Vec::new(),
            read,
            read_unknown: false,
            draft: String::new(),
            unread: 0,
            mentions: 0,
            complete: false,
            store_exhausted: false,
            channel_key: None,
            place: Arrangement::default(),
            modes: BTreeMap::new(),
            online: None,
            away: false,
            names: None,
        }
    }

    /// Puts a message where its time belongs: after all others of the same
    /// time, but before own ones that are still on their way.
    pub(crate) fn insert(&mut self, message: ChatMessage) {
        let at = if message.delivery.is_waiting() {
            self.messages.len()
        } else {
            self.messages.partition_point(|m| !m.delivery.is_waiting() && m.time <= message.time)
        };
        self.messages.insert(at, Arc::new(message));
    }

    /// Puts a message before all others of the same time, but not before the
    /// position `from`. Returns where it is.
    pub(crate) fn insert_older(&mut self, message: ChatMessage, from: usize) -> usize {
        let at = self
            .messages
            .partition_point(|m| !m.delivery.is_waiting() && m.time < message.time)
            .max(from.min(self.messages.len()));
        self.messages.insert(at, Arc::new(message));
        at
    }

    pub(crate) fn position(&self, msgid: &str) -> Option<usize> {
        // Most requests are about recent messages.
        self.messages.iter().rposition(|m| m.msgid.as_deref() == Some(msgid))
    }

    /// The message with this `msgid`, to change it.
    pub(crate) fn find_mut(&mut self, msgid: &str) -> Option<&mut ChatMessage> {
        let at = self.position(msgid)?;
        Some(Arc::make_mut(&mut self.messages[at]))
    }

    /// Drops the oldest messages when there are too many. They stay in the
    /// database.
    pub(crate) fn trim(&mut self, open: bool) {
        let max = if open { OPEN_WINDOW } else { IDLE_WINDOW };
        // Not on every message: removing from the front moves all others.
        if self.messages.len() > max + max / 4 {
            let gone: Vec<_> = self.messages.drain(..self.messages.len() - max).collect();
            // What the server never got is nowhere else.
            self.messages.splice(0..0, gone.into_iter().filter(|m| !m.delivery.is_done()));
            self.complete = false;
            self.store_exhausted = false;
        }
    }

    /// Counts what is unread. `is_mention` decides what calls for attention.
    pub(crate) fn recount(
        &mut self,
        counts: impl Fn(&ChatMessage) -> bool,
        is_mention: impl Fn(&ChatMessage) -> bool,
    ) {
        let unread = self
            .messages
            .iter()
            .rev()
            .filter(|m| m.delivery.is_done())
            .take_while(|m| m.time > self.read)
            .filter(|m| !m.own && !matches!(m.kind, MessageKind::Event(_)) && counts(m));
        (self.unread, self.mentions) =
            unread.fold((0, 0), |(all, mentions), m| (all + 1, mentions + usize::from(is_mention(m))));
    }

    /// The time of the newest message that everybody has. One that waits here
    /// says nothing about what was missed.
    #[must_use]
    pub fn newest(&self) -> i64 {
        self.messages.iter().rev().find(|m| m.delivery.is_done()).map_or(0, |m| m.time)
    }

    /// The oldest message that everybody has.
    pub(crate) fn oldest(&self) -> Option<&Arc<ChatMessage>> {
        self.messages.iter().find(|m| m.delivery.is_done())
    }

    /// Puts older messages before all others.
    pub(crate) fn prepend(&mut self, older: Vec<ChatMessage>) {
        let at = self.messages.iter().position(|m| m.delivery.is_done()).unwrap_or(0);
        let unsent: Vec<_> = self.messages.drain(..at).collect();
        self.messages.splice(0..0, older.into_iter().map(Arc::new));
        for message in unsent {
            self.insert(Arc::unwrap_or_clone(message));
        }
    }

    /// An own message in one of these states that has this text, the oldest
    /// first.
    pub(crate) fn unconfirmed(&self, text: &str, states: &[Delivery]) -> Option<usize> {
        self.messages.iter().position(|m| m.own && states.contains(&m.delivery) && m.text == text)
    }

    /// Own messages that the server never confirmed.
    pub(crate) fn unsent(&self) -> impl Iterator<Item = &Arc<ChatMessage>> {
        self.messages.iter().filter(|m| m.own && !m.delivery.is_done())
    }

    /// How many unread messages the person is told about.
    pub(crate) fn calling(&self) -> usize {
        if self.place.every { self.unread } else { self.mentions }
    }

    #[must_use]
    pub const fn is_muted(&self, now: i64) -> bool {
        self.place.muted > now
    }
}
