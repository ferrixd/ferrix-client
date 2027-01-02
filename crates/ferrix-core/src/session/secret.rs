//! Encrypted conversations: which ones are, whom they are with, and what
//! waits to be encrypted or decrypted.
//!
//! A conversation that is encrypted stays so until the person turns that off.
//! Nothing the server says, and no failure, makes anything go out readable
//! there. The work itself is done by the worker of the network
//! (`engine/secrets.rs`).

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::sync::Arc;

use ferrix_e2ee::{Content, FALLBACK_TEXT, Fits, Locked, MESSAGE_TAG, Opened, Place, Trust, cut_text};
use ferrix_irc::{Message, time};
use ferrix_storage::{ChatMessage, Delivery, MessageKind, Seal, Sealed};
use serde::{Deserialize, Serialize};

use super::ask::Asked;
use super::{BufferKind, Notice, Phase, Session, StoreOp};
use crate::answer::Answer;
use crate::secrets::{KeyQuestion, KeyStatus, Reply, Request, Secrecy, Standing, Unsealed};

const CAP: &str = "ferrix.chat/e2ee";
const POLICY: &str = "ferrix.chat/E2EE";

/// How long something waits until it is known whether, and for whom, to
/// encrypt it.
const PATIENCE: i64 = 45_000;
/// Former names of a channel that are remembered.
const MAX_NAMES: usize = 8;
/// Encrypted reactions that are kept until there is a key for them.
const MAX_LOCKED: usize = 500;

/// What is remembered for an account.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Memory {
    /// Conversations by [`Place::key`]: 0 if they are encrypted, or since
    /// when not any more.
    places: BTreeMap<String, i64>,
    /// The account behind a nickname one has an encrypted conversation with.
    peers: BTreeMap<String, String>,
    /// Former names of channels.
    names: BTreeMap<String, Vec<String>>,
}

/// Something to send.
#[derive(Debug, Clone)]
pub(super) enum What {
    Say { text: String, kind: MessageKind, reply: Option<String>, voice: Option<String>, file: bool },
    React { msgid: String, emoji: String, on: bool },
}

/// Something that waits until it is known how to send it.
#[derive(Debug)]
struct Waiting {
    what: What,
    /// The line that shows it meanwhile.
    line: Option<i64>,
    since: i64,
}

/// Something that is being encrypted.
#[derive(Debug)]
struct Sealing {
    key: String,
    name: String,
    /// Whether it is a line, or a reaction.
    line: bool,
}

/// Something that is being decrypted.
#[derive(Debug)]
struct Opening {
    key: String,
    message: ChatMessage,
    live: bool,
    reaction: bool,
    /// The database has it already.
    saved: bool,
}

#[derive(Debug, Default)]
pub(super) struct Secrets {
    /// The account that the worker is for, folded.
    account: String,
    pub(super) standing: Standing,
    memories: BTreeMap<String, Memory>,
    outbox: BTreeMap<String, VecDeque<Waiting>>,
    sealing: HashMap<i64, Sealing>,
    opening: HashMap<i64, Opening>,
    locked_reactions: VecDeque<Opening>,
    /// Direct conversations with encrypted messages, before it is known whom
    /// they are with.
    early: BTreeMap<String, i64>,
    /// Conversations the person wants to have encrypted, or not any more, as
    /// soon as it is known whom they are with.
    turning: BTreeMap<String, bool>,
}

/// What is known on this connection only.
#[derive(Debug, Default)]
pub(super) struct Facts {
    /// Channels whose modes are known. A `JOIN` does not tell them.
    modes: BTreeSet<String>,
    modes_asked: BTreeSet<String>,
    /// Channels whose members' accounts are known.
    pub(super) accounts: BTreeSet<String>,
    /// The accounts behind nicknames, as far as they have one.
    looked: HashMap<String, Option<String>>,
    looking: BTreeSet<String>,
    /// What was wrong with a piece of the upload under way.
    pub(super) trouble: Vec<Message>,
}

/// What to do with something for a conversation.
enum Step {
    Plain,
    Seal,
    /// Something has to be found out first.
    Ask,
    Refuse(&'static str),
}

impl Session {
    // --- what is known ---

    fn policy(&self) -> &str {
        self.link.isupport.get(POLICY).filter(|p| matches!(*p, "optional" | "required")).unwrap_or("off")
    }

    /// Whose memory it is: the account that logs in here, also when the
    /// server says otherwise.
    fn owner(&self) -> String {
        let login = self.identity.credentials.as_ref().map(|c| c.account.as_str());
        let account =
            self.account.as_deref().or(Some(self.secrets.account.as_str()).filter(|a| !a.is_empty()));
        self.fold(account.or(login).unwrap_or_default())
    }

    fn memory(&self) -> Option<&Memory> {
        self.secrets.memories.get(&self.owner())
    }

    /// Changes what is remembered, and saves it.
    fn remember(&mut self, change: impl FnOnce(&mut Memory)) {
        let owner = self.owner();
        let memory = self.secrets.memories.entry(owner.clone()).or_default();
        change(memory);
        let value = serde_json::to_vec(memory).unwrap_or_default();
        self.changes.store.push(StoreOp::Memory { account: owner, value });
        self.changes.buffers = true;
    }

    /// Brings back what was remembered for an account.
    pub fn restore_memory(&mut self, account: &str, value: &[u8]) {
        if let Ok(memory) = serde_json::from_slice(value) {
            self.secrets.memories.insert(account.to_owned(), memory);
        }
    }

    #[must_use]
    pub const fn standing(&self) -> &Standing {
        &self.secrets.standing
    }

    /// The name of this device in the directory of the server, while it can
    /// be taken off there.
    pub fn key_device(&self) -> Option<&str> {
        let running = matches!(self.secrets.standing.status, KeyStatus::Ready | KeyStatus::Pending);
        self.secrets.standing.device.as_deref().filter(|_| running && self.phase == Phase::Online)
    }

    /// The account is logged in, or the server says what it can: starts the
    /// encryption when all of that is there.
    pub(super) fn check_secrets(&mut self) {
        if self.phase != Phase::Online {
            return;
        }
        let caps = [CAP, "echo-message", "labeled-response"].iter().all(|cap| self.link.caps.has(cap));
        let status = match &self.account {
            _ if self.policy() == "off" || !caps || !self.options.keys => KeyStatus::Off,
            None => KeyStatus::Guest,
            Some(account) => {
                let account = self.fold(account);
                let now = self.secrets.standing.status;
                if self.secrets.account == account && !matches!(now, KeyStatus::Off | KeyStatus::Guest) {
                    return;
                }
                self.secrets.account.clone_from(&account);
                self.changes.secrets.push(Request::Start { account });
                KeyStatus::Starting
            }
        };
        if self.secrets.standing.status != status {
            self.secrets.standing = Standing { status, ..Standing::default() };
            self.changes.network = true;
            self.changes.buffers = true;
        }
        self.pump_all();
    }

    /// Whether this device can take part, now or once it has started.
    fn takes_part(&self) -> bool {
        let status = self.secrets.standing.status;
        self.policy() != "off" && !matches!(status, KeyStatus::Off | KeyStatus::Guest | KeyStatus::Failed)
    }

    /// Whether the server takes nothing else there.
    fn is_required(&self, key: &str) -> bool {
        let channel = |b: &super::Buffer| b.kind == BufferKind::Channel && b.modes.contains_key("E");
        self.policy() == "required" || self.buffers.get(key).is_some_and(channel)
    }

    /// The account that uses the nickname of a direct conversation now.
    fn present(&self, key: &str) -> Option<String> {
        let buffer = self.buffers.get(key)?;
        let said = || {
            let theirs = |m: &&Arc<ChatMessage>| m.account.is_some() && self.fold(&m.nick) == key;
            buffer.messages.iter().rev().find(theirs).and_then(|m| m.account.clone())
        };
        let looked = || self.link.facts.looked.get(key).cloned().flatten();
        self.account_of(&buffer.name).or_else(said).or_else(looked).map(|account| self.fold(&account))
    }

    fn known_peer(&self, key: &str) -> Option<&String> {
        self.memory()?.peers.get(key)
    }

    /// The account a direct conversation is with, as far as it is known.
    fn peer_of(&self, key: &str) -> Option<String> {
        self.known_peer(key).cloned().or_else(|| self.present(key))
    }

    /// The account now behind the nickname of a direct conversation, when it
    /// is another one than before.
    fn stranger(&self, key: &str) -> Option<String> {
        let known = self.known_peer(key)?;
        self.present(key).filter(|now| now != known)
    }

    fn place(&self, key: &str) -> Option<Place> {
        match self.buffers.get(key)?.kind {
            BufferKind::Server => None,
            BufferKind::Channel => Some(Place::Channel(key.to_owned())),
            BufferKind::Direct => Some(Place::direct(&self.owner(), &self.peer_of(key)?)),
        }
    }

    fn remembered(&self, place: &Place) -> Option<i64> {
        self.memory()?.places.get(&place.key()).copied()
    }

    /// Whether what is written in a conversation is encrypted.
    #[must_use]
    pub fn encrypts(&self, key: &str) -> bool {
        if self.buffers.get(key).is_none_or(|b| b.kind == BufferKind::Server) {
            return false;
        }
        self.is_required(key)
            || match self.place(key) {
                Some(place) => self.remembered(&place) == Some(0),
                None => self.secrets.early.contains_key(key),
            }
    }

    /// What a conversation has to do with encryption.
    #[must_use]
    pub fn secrecy(&self, key: &str) -> Secrecy {
        let Some(buffer) = self.buffers.get(key).filter(|b| b.kind != BufferKind::Server) else {
            return Secrecy::default();
        };
        let direct = buffer.kind == BufferKind::Direct;
        Secrecy {
            on: self.encrypts(key),
            available: self.takes_part(),
            required: self.is_required(key),
            peer: if direct { self.peer_of(key) } else { None },
            stranger: if direct { self.stranger(key) } else { None },
        }
    }

    /// Whether what is written there may be read by the server. In an
    /// encrypted conversation, a command for a bot would tell what it is
    /// about.
    pub(super) fn may_write_readable(&self, key: &str) -> bool {
        !self.encrypts(key) && !self.modes_missing(key) && !self.is_reading(key)
    }

    /// Whether a line that the person wrote themselves may go out: not if it
    /// is for an encrypted conversation.
    pub(super) fn may_send_raw(&self, message: &Message) -> bool {
        if !matches!(message.command.to_ascii_uppercase().as_str(), "PRIVMSG" | "NOTICE" | "TAGMSG") {
            return true;
        }
        message.param(0).split(',').all(|target| {
            let key = self.fold(self.link.isupport.strip_status(target));
            if self.buffers.contains_key(&key) {
                return self.may_write_readable(&key);
            }
            let known = |memory: &Memory| {
                let peer = memory.peers.get(&key).unwrap_or(&key);
                let direct = Place::direct(&self.owner(), peer).key();
                memory.places.get(&key).or_else(|| memory.places.get(&direct)) == Some(&0)
            };
            self.policy() != "required" && !self.memory().is_some_and(known)
        })
    }

    /// Whether there may be something in a conversation, or in any, that the
    /// server must not learn by being asked to search for it.
    pub(super) fn has_secrets(&self) -> bool {
        self.policy() == "required"
            || self.memory().is_some_and(|memory| !memory.places.is_empty())
            || self.buffers.keys().any(|key| self.encrypts(key) || self.modes_missing(key))
    }

    /// Encrypted messages are being read, and it is not known yet whether
    /// they belong there.
    fn is_reading(&self, key: &str) -> bool {
        self.secrets.opening.values().any(|opening| opening.key == key)
    }

    // --- finding out ---

    fn modes_missing(&self, key: &str) -> bool {
        self.policy() != "off"
            && self.can_ask()
            && self.buffers.get(key).is_some_and(|b| b.kind == BufferKind::Channel && b.joined)
            && !self.link.facts.modes.contains(key)
    }

    /// Asks for the modes of a channel, when one of them may say that it
    /// takes nothing but encrypted messages.
    pub(super) fn learn_modes(&mut self, key: &str) {
        if !self.modes_missing(key) || !self.link.facts.modes_asked.insert(key.to_owned()) {
            return;
        }
        let Some(name) = self.buffers.get(key).map(|b| b.name.clone()) else { return };
        self.ask(Asked::Secrecy(key.to_owned()), Message::new("MODE", [name]));
    }

    pub(super) fn on_secrecy(&mut self, key: &str, answer: &[Message]) {
        // Joined again meanwhile, it is another question.
        if !self.link.facts.modes_asked.remove(key) {
            return;
        }
        if let Some(message) = answer.iter().find(|m| m.command == "324") {
            self.message(message, None);
            self.link.facts.modes.insert(key.to_owned());
            self.changes.buffers = true;
            self.changes.bots = true;
            self.pump(key);
            for part in self.secrets.outbox.keys().cloned().collect::<Vec<_>>() {
                self.pump(&part);
            }
        } else {
            self.give_up(key, "undecided");
        }
    }

    /// A channel was joined, left or renamed: its modes may be others.
    pub(super) fn forget_modes(&mut self, key: &str) {
        self.link.facts.modes.remove(key);
        self.link.facts.modes_asked.remove(key);
        self.link.facts.accounts.remove(key);
    }

    /// Somebody else may use this nickname from now on.
    pub(super) fn forget_person(&mut self, key: &str) {
        if self.link.facts.looked.remove(key).is_some() {
            self.changes.buffers = true;
        }
    }

    fn look_up(&mut self, key: &str) {
        let Some(name) = self.buffers.get(key).map(|b| b.name.clone()) else { return };
        if self.link.facts.looking.insert(key.to_owned())
            && !self.ask(Asked::Account(key.to_owned()), Message::new("WHOIS", [name]))
        {
            self.link.facts.looking.remove(key);
            self.give_up(key, "undecided");
        }
    }

    /// The answer to the question which account a nickname has.
    pub(super) fn on_account_of(&mut self, key: &str, answer: &[Message]) {
        let has = |command: &str| answer.iter().any(|m| m.command == command);
        let account = answer.iter().find(|m| m.command == "330").map(|m| self.fold(m.param(2)));
        if !has("311") && !has("318") && !has("401") {
            self.link.facts.looking.remove(key);
            self.give_up(key, "undecided");
        } else if has("311") {
            self.found_account(key, account);
        } else if self.remembered(&Place::direct(&self.owner(), key)).is_some() {
            self.found_account(key, Some(key.to_owned()));
        } else if self.takes_part() {
            // Nobody is there. When an account of that name has keys, the
            // server keeps the message for it.
            self.changes.secrets.push(Request::HasKeys { account: key.to_owned() });
        } else {
            self.found_account(key, None);
        }
    }

    fn found_account(&mut self, key: &str, account: Option<String>) {
        self.link.facts.looking.remove(key);
        self.link.facts.looked.insert(key.to_owned(), account);
        self.changes.buffers = true;
        if self.peer_of(key).is_some()
            && let Some(at) = self.secrets.early.remove(key)
        {
            self.noticed(key, at);
        }
        if let Some(on) = self.secrets.turning.remove(key) {
            if on && self.place(key).is_none() {
                // What was written since then was meant to be encrypted.
                for waiting in self.secrets.outbox.remove(key).into_iter().flatten() {
                    self.fail_waiting(key, waiting, Unsealed { code: "no-account", who: String::new() });
                }
            }
            self.turn_known(key, on);
        }
        self.pump(key);
    }

    /// Whether a direct conversation can be an encrypted one: here, or
    /// because others are, also while this device cannot encrypt.
    fn may_be_secret(&self) -> bool {
        let direct = |(place, on): (&String, &i64)| *on == 0 && place.starts_with('@');
        self.takes_part() || self.memory().is_some_and(|memory| memory.places.iter().any(direct))
    }

    fn decide(&mut self, key: &str) -> Step {
        if self.encrypts(key) {
            return Step::Seal;
        }
        if self.secrets.turning.get(key) == Some(&true) {
            // It is being turned on right now.
            return Step::Ask;
        }
        let Some(name) = self.buffers.get(key).map(|b| b.name.clone()) else { return Step::Plain };
        // `@#channel` is a part of the members of a channel. A message for
        // them cannot be encrypted.
        let whole = self.link.isupport.strip_status(&name);
        if whole.len() < name.len() {
            let channel = self.fold(whole);
            if self.encrypts(&channel) {
                return Step::Refuse("raw");
            }
            if self.modes_missing(&channel) {
                self.learn_modes(&channel);
                return Step::Ask;
            }
            return Step::Plain;
        }
        if self.is_reading(key) {
            return Step::Ask;
        }
        if self.modes_missing(key) {
            self.learn_modes(key);
            return Step::Ask;
        }
        let direct = self.kind_of(&name) == BufferKind::Direct;
        if direct
            && self.can_ask()
            && self.may_be_secret()
            && self.peer_of(key).is_none()
            && !self.link.facts.looked.contains_key(key)
        {
            self.look_up(key);
            return Step::Ask;
        }
        Step::Plain
    }

    // --- turning it on and off ---

    /// The person turns the encryption of a conversation on or off.
    pub(super) fn turn(&mut self, conversation: &str, on: bool) {
        let key = self.fold(conversation);
        let Some(kind) = self.buffers.get(&key).map(|b| b.kind) else { return };
        if kind == BufferKind::Direct && self.known_peer(&key).is_none() && self.can_ask() {
            self.link.facts.looked.remove(&key);
            self.secrets.turning.insert(key.clone(), on);
            self.look_up(&key);
        } else {
            self.turn_known(&key, on);
        }
    }

    fn turn_known(&mut self, key: &str, on: bool) {
        self.secrets.early.remove(key);
        match self.place(key) {
            Some(place) => self.mark(key, &place, on),
            None if on => {
                let nick = self.buffers.get(key).map(|b| b.name.clone()).unwrap_or_default();
                self.tell(Notice::NoAccount { nick });
            }
            None => {}
        }
        self.changes.buffers = true;
        self.changes.bots = true;
    }

    fn mark(&mut self, key: &str, place: &Place, on: bool) {
        let direct = matches!(place, Place::Direct(_));
        let peer = self.peer_of(key).filter(|_| direct && on);
        self.remember(|memory| {
            memory.places.insert(place.key(), if on { 0 } else { time::now() });
            if let Some(peer) = peer {
                memory.peers.insert(key.to_owned(), peer);
            }
        });
        self.changes.messages.insert(key.to_owned());
        self.changes.bots = true;
        if self.takes_part() {
            self.changes.secrets.push(Request::Encrypts { place: place.clone(), on });
        }
    }

    /// Somebody writes encrypted there: so do we from now on.
    fn noticed(&mut self, key: &str, at: i64) {
        let status = self.secrets.standing.status;
        // A guest can still write where encryption is not required.
        if self.policy() == "off" || matches!(status, KeyStatus::Off | KeyStatus::Guest) {
            return;
        }
        let Some(place) = self.place(key) else {
            self.secrets.early.insert(key.to_owned(), at);
            self.changes.buffers = true;
            if !self.link.facts.looked.contains_key(key) && self.can_ask() {
                self.look_up(key);
            }
            return;
        };
        match self.remembered(&place) {
            Some(0) => {}
            Some(off) if at <= off => {}
            _ => self.mark(key, &place, true),
        }
    }

    /// The person goes on with whoever has the nickname now.
    pub(super) fn accept_stranger(&mut self, conversation: &str) {
        let key = self.fold(conversation);
        if let Some(now) = self.stranger(&key) {
            self.remember(|memory| {
                memory.peers.insert(key.clone(), now);
            });
            if let Some(place) = self.place(&key) {
                self.mark(&key, &place, true);
            }
        }
    }

    /// A channel has another name now.
    pub(super) fn rename_secret(&mut self, from: &str, to: &str) {
        self.forget_modes(from);
        self.forget_modes(to);
        if from == to {
            return;
        }
        if let Some(waiting) = self.secrets.outbox.remove(from) {
            self.secrets.outbox.insert(to.to_owned(), waiting);
        }
        let keys = self.secrets.opening.values_mut().chain(&mut self.secrets.locked_reactions);
        for key in keys.map(|o| &mut o.key).chain(self.secrets.sealing.values_mut().map(|s| &mut s.key)) {
            if key == from {
                to.clone_into(key);
            }
        }
        let Some(on) = self.memory().and_then(|memory| memory.places.get(from).copied()) else { return };
        self.remember(|memory| {
            memory.places.insert(to.to_owned(), on);
            let mut names = vec![from.to_owned()];
            names.extend(memory.names.get(from).cloned().unwrap_or_default());
            names.extend(memory.names.get(to).cloned().unwrap_or_default());
            let mut seen = BTreeSet::new();
            names.retain(|name| seen.insert(name.clone()));
            names.truncate(MAX_NAMES);
            memory.names.insert(to.to_owned(), names);
        });
    }

    // --- sending ---

    /// Sends something, encrypted or not, as soon as it is clear how.
    pub(super) fn deliver(&mut self, key: &str, what: What) {
        if !self.secrets.outbox.contains_key(key) && matches!(self.decide(key), Step::Plain) {
            self.send_readable(key, what);
            return;
        }
        // A look-up that failed right away.
        if self.phase != Phase::Online {
            if let What::Say { text, kind, reply, voice, .. } = what {
                self.queue(key, &text, kind, reply.as_deref(), voice);
            }
            return;
        }
        let line = match &what {
            What::Say { text, kind, reply, voice, .. } => {
                Some(self.show_own(key, text, *kind, reply.as_deref(), voice.clone(), false))
            }
            What::React { .. } => None,
        };
        let waiting = Waiting { what, line, since: time::now() };
        self.secrets.outbox.entry(key.to_owned()).or_default().push_back(waiting);
        self.pump(key);
    }

    fn send_readable(&mut self, key: &str, what: What) {
        match what {
            What::Say { text, voice, file: true, .. } => self.say_file(key, &text, voice),
            What::Say { text, kind, reply, .. } => self.say_plain(key, &text, kind, reply.as_deref()),
            What::React { msgid, emoji, on } => self.react_plain(key, &msgid, &emoji, on),
        }
    }

    fn pump_all(&mut self) {
        for key in self.secrets.outbox.keys().cloned().collect::<Vec<_>>() {
            self.pump(&key);
        }
    }

    /// Goes on with what waits in a conversation.
    pub(super) fn pump(&mut self, key: &str) {
        while self.secrets.outbox.get(key).is_some_and(|waiting| !waiting.is_empty()) {
            let target = match self.decide(key) {
                Step::Ask => return,
                Step::Plain => Ok(None),
                Step::Refuse(code) => Err(Unsealed { code, who: String::new() }),
                Step::Seal => match self.audience(key) {
                    Ok(None) => return,
                    other => other,
                },
            };
            let Some(next) = self.secrets.outbox.get_mut(key).and_then(VecDeque::pop_front) else { break };
            match target {
                Err(why) => self.fail_waiting(key, next, why),
                Ok(target) => {
                    if let Some(line) = next.line {
                        self.take_line(key, line);
                    }
                    match target {
                        None => self.send_readable(key, next.what),
                        Some((place, accounts)) => self.seal(key, &place, &accounts, next.what),
                    }
                }
            }
        }
        self.secrets.outbox.remove(key);
    }

    fn take_line(&mut self, key: &str, id: i64) {
        if let Some(buffer) = self.buffers.get_mut(key) {
            buffer.messages.retain(|m| m.id != id);
            self.changes.messages.insert(key.to_owned());
        }
    }

    /// For whom to encrypt something in a conversation; `None` if that has to
    /// be found out first.
    #[allow(clippy::type_complexity)]
    fn audience(&mut self, key: &str) -> Result<Option<(Place, Vec<String>)>, Unsealed> {
        let fail = |code| Err(Unsealed { code, who: String::new() });
        match self.secrets.standing.status {
            _ if self.policy() == "off" => return fail("off"),
            KeyStatus::Ready => {}
            KeyStatus::Starting => return Ok(None),
            KeyStatus::Off => return fail("off"),
            KeyStatus::Guest => return fail("guest"),
            KeyStatus::Failed => return fail("failed"),
            KeyStatus::Pending => return fail("pending"),
            KeyStatus::Removed => return fail("removed"),
        }
        if let Some(who) = self.stranger(key) {
            return Err(Unsealed { code: "stranger", who });
        }
        if self.buffers.get(key).is_some_and(|b| b.kind == BufferKind::Channel) {
            let Some(accounts) = self.member_accounts(key) else { return Ok(None) };
            return Ok(Some((Place::Channel(key.to_owned()), accounts)));
        }
        if let Some(peer) = self.peer_of(key) {
            return Ok(Some((Place::direct(&self.owner(), &peer), vec![peer])));
        }
        if self.link.facts.looked.contains_key(key) {
            return fail("no-account");
        }
        self.look_up(key);
        Ok(None)
    }

    /// The accounts of the members of a channel, once they are known.
    fn member_accounts(&mut self, key: &str) -> Option<Vec<String>> {
        let me = self.fold(&self.nick);
        let buffer = self.buffers.get(key)?;
        if !buffer.members.contains_key(&me) {
            // The list of members is still on its way.
            return None;
        }
        let missing = buffer.members.iter().any(|(nick, member)| *nick != me && member.account.is_none());
        if missing && !self.link.facts.accounts.contains(key) {
            self.look(key);
            // It may be one that cannot be asked about.
            if self.link.looked.contains(key) {
                return None;
            }
        }
        let members = &self.buffers.get(key)?.members;
        let others = members.iter().filter(|(nick, _)| **nick != me);
        let accounts: BTreeSet<String> =
            others.filter_map(|(_, member)| Some(self.fold(member.account.as_deref()?))).collect();
        Some(accounts.into_iter().collect())
    }

    fn seal(&mut self, key: &str, place: &Place, accounts: &[String], what: What) {
        let Some(buffer) = self.buffers.get(key) else { return };
        let (name, strict) = (buffer.name.clone(), buffer.kind == BufferKind::Direct);
        let mut contents = Vec::new();
        match what {
            What::Say { text, kind, reply, voice, .. } => {
                for (index, piece) in cut_text(&text).into_iter().enumerate() {
                    let reply = reply.clone().filter(|_| index == 0);
                    let id = self.show_own(key, piece, kind, reply.as_deref(), voice.clone(), true);
                    contents.push((
                        id,
                        Content {
                            text: Some(piece.to_owned()),
                            action: kind == MessageKind::Action,
                            reply,
                            voice: voice.clone(),
                            ..Content::new(place.clone())
                        },
                    ));
                }
            }
            What::React { msgid, emoji, on } => {
                let (react, unreact) = if on { (Some(emoji), None) } else { (None, Some(emoji)) };
                let reply = Some(msgid);
                contents
                    .push((self.next_id(), Content { reply, react, unreact, ..Content::new(place.clone()) }));
            }
        }
        for (id, content) in contents {
            let sealing = Sealing { key: key.to_owned(), name: name.clone(), line: content.text.is_some() };
            self.secrets.sealing.insert(id, sealing);
            let (content, accounts) = (Box::new(content), accounts.to_vec());
            self.changes.secrets.push(Request::Seal { id, content, accounts, strict });
        }
    }

    fn on_sealed(&mut self, id: i64, value: Result<String, Unsealed>) {
        let Some(Sealing { key, name, line }) = self.secrets.sealing.remove(&id) else { return };
        let value = match value {
            Ok(value) => value,
            Err(why) => {
                if line {
                    self.unsealed(&key, id, why);
                } else {
                    self.tell(Notice::NotEncrypted { code: why.code, who: why.who });
                }
                return;
            }
        };
        // It has another name meanwhile, and was encrypted for the old one.
        if self.phase != Phase::Online || self.buffers.get(&key).is_none_or(|b| b.name != name) {
            self.unsealed(&key, id, Unsealed { code: "error", who: String::new() });
            return;
        }
        if line {
            let message =
                Message::new("PRIVMSG", [name.as_str(), FALLBACK_TEXT]).with_tag(MESSAGE_TAG, value);
            self.send_labelled(&key, id, message);
        } else {
            let message = Message::new("TAGMSG", [name]).with_tag(MESSAGE_TAG, value);
            self.send(&message.with_tag("+draft/persist", ""));
        }
        self.noticed(&key, time::now());
        if self.known_peer(&key).is_none()
            && let Some(Place::Direct(_)) = self.place(&key)
            && let Some(peer) = self.peer_of(&key)
        {
            self.remember(|memory| {
                memory.peers.insert(key, peer);
            });
        }
    }

    /// Says at a line that it was not sent.
    fn unsealed(&mut self, key: &str, id: i64, why: Unsealed) {
        if let Some(buffer) = self.buffers.get_mut(key)
            && let Some(message) = buffer.messages.iter_mut().find(|m| m.id == id)
        {
            let message = Arc::make_mut(message);
            if why.code == "offline" && self.phase != Phase::Online {
                // It never left, so it can go by itself later.
                message.delivery = Delivery::Queued;
                message.sealed = None;
            } else {
                message.delivery = Delivery::Unsealed { code: why.code, who: why.who };
            }
            self.changes.messages.insert(key.to_owned());
        }
    }

    fn fail_waiting(&mut self, key: &str, waiting: Waiting, why: Unsealed) {
        match waiting.line {
            Some(id) => self.unsealed(key, id, why),
            None => self.tell(Notice::NotEncrypted { code: why.code, who: why.who }),
        }
    }

    /// It cannot be found out how to send what waits in a conversation.
    fn give_up(&mut self, key: &str, code: &'static str) {
        for waiting in self.secrets.outbox.remove(key).into_iter().flatten() {
            self.fail_waiting(key, waiting, Unsealed { code, who: String::new() });
        }
        if self.secrets.turning.remove(key).is_some() {
            self.tell(Notice::NotEncrypted { code, who: String::new() });
        }
    }

    pub(super) fn secrets_tick(&mut self, now: i64) {
        let late = |w: &VecDeque<Waiting>| w.front().is_some_and(|w| now - w.since > PATIENCE);
        let late: Vec<String> =
            self.secrets.outbox.iter().filter(|(_, w)| late(w)).map(|(key, _)| key.clone()).collect();
        for key in late {
            let starting = self.secrets.standing.status == KeyStatus::Starting && self.encrypts(&key);
            self.give_up(&key, if starting { "starting" } else { "undecided" });
        }
    }

    /// The connection is gone. What was not sent is not sent later: the
    /// person may have said it elsewhere by then.
    pub(super) fn reset_secrets(&mut self) {
        for key in self.secrets.outbox.keys().cloned().collect::<Vec<_>>() {
            self.give_up(&key, "offline");
        }
        self.secrets.turning.clear();
        for (id, Sealing { key, line, .. }) in std::mem::take(&mut self.secrets.sealing) {
            if line {
                self.unsealed(&key, id, Unsealed { code: "offline", who: String::new() });
            }
        }
        if self.secrets.standing.status != KeyStatus::Off {
            self.secrets.standing = Standing::default();
        }
    }

    // --- receiving ---

    /// Whom a message may be for: this conversation, whoever wrote it.
    fn fits(&self, key: &str, account: Option<&str>) -> Fits {
        if self.buffers.get(key).is_some_and(|b| b.kind == BufferKind::Channel) {
            let former = self.memory().and_then(|memory| memory.names.get(key)).cloned().unwrap_or_default();
            return Fits::Places(std::iter::once(key.to_owned()).chain(former).map(Place::Channel).collect());
        }
        let me = self.owner();
        let sender = account.map(|account| self.fold(account));
        let peer = if sender.as_ref() == Some(&me) { self.peer_of(key) } else { sender };
        match peer {
            Some(peer) => Fits::Places(vec![Place::direct(&me, &peer)]),
            None => Fits::DirectWith(me),
        }
    }

    /// Lets the worker decrypt a line that shows nothing yet.
    pub(super) fn open_line(&mut self, key: &str, message: ChatMessage, live: bool, saved: bool) {
        self.open_sealed(Opening { key: key.to_owned(), message, live, reaction: false, saved });
    }

    /// An encrypted reaction.
    pub(super) fn open_reaction(&mut self, key: &str, message: &Message, at: i64, live: bool) {
        if let Some(message) = self.chat_message(message, at) {
            self.open_sealed(Opening { key: key.to_owned(), message, live, reaction: true, saved: true });
        }
    }

    fn sealed_of(&self, key: &str, message: &ChatMessage, value: &str) -> ferrix_e2ee::Sealed {
        ferrix_e2ee::Sealed {
            value: value.to_owned(),
            account: message.account.as_deref().map(|account| self.fold(account)),
            msgid: message.msgid.clone(),
            time: message.time,
            fits: self.fits(key, message.account.as_deref()),
        }
    }

    /// A message was deleted, also if it is still being decrypted.
    pub(super) fn forget_sealed(&mut self, msgid: &str) {
        self.secrets.opening.retain(|_, opening| opening.message.msgid.as_deref() != Some(msgid));
        if self.memory().is_some_and(|memory| !memory.places.is_empty()) {
            self.changes.secrets.push(Request::Forget { msgid: msgid.to_owned() });
        }
    }

    fn open_sealed(&mut self, opening: Opening) {
        let message = &opening.message;
        let Some(sealed) = &message.sealed else { return };
        let (id, live) = (message.id, opening.live);
        let sealed = Box::new(self.sealed_of(&opening.key, message, &sealed.value));
        self.secrets.opening.insert(id, opening);
        self.changes.secrets.push(Request::Open { id, sealed, live });
    }

    /// Tries again to read what had no key before.
    fn reopen_all(&mut self) {
        for key in self.buffers.keys().cloned().collect::<Vec<_>>() {
            self.reopen(&key);
        }
        for opening in std::mem::take(&mut self.secrets.locked_reactions) {
            self.open_sealed(opening);
        }
    }

    pub(super) fn reopen(&mut self, key: &str) {
        let Some(buffer) = self.buffers.get(key) else { return };
        let locked = |m: &&Arc<ChatMessage>| m.sealed.as_ref().is_some_and(|s| s.seal == Seal::Unknown);
        let locked: Vec<ChatMessage> = buffer
            .messages
            .iter()
            .filter(locked)
            .filter(|m| !self.secrets.opening.contains_key(&m.id))
            .map(|m| ChatMessage::clone(m))
            .collect();
        for message in locked {
            self.open_line(key, message, false, true);
        }
    }

    fn on_opened(&mut self, id: i64, opened: Opened) {
        // Own echoes are only recorded.
        let Some(mut opening) = self.secrets.opening.remove(&id) else { return };
        let key = opening.key.clone();
        let at = opening.message.time;
        let telling = matches!(&opened, Opened::Content { .. } | Opened::Locked { why: Locked::Unknown, .. });
        let content = match opened {
            Opened::Content { content, trust } => {
                let account = opening.message.account.as_deref().map(|account| self.fold(account));
                let theirs = self.fold(&opening.message.nick) == key;
                let stranger =
                    theirs && self.known_peer(&key).is_some_and(|known| Some(known) != account.as_ref());
                let seal = match trust {
                    _ if stranger => Seal::Changed,
                    Trust::Verified => Seal::Verified,
                    Trust::Known => Seal::Known,
                    Trust::Changed => Seal::Changed,
                };
                Ok((content, seal))
            }
            Opened::Locked { why, .. } => Err(match why {
                Locked::Unknown => Seal::Unknown,
                Locked::Foreign => Seal::Foreign,
                Locked::Replay => Seal::Replay,
                Locked::Broken => Seal::Broken,
            }),
        };
        if opening.reaction {
            self.on_open_reaction(opening, content);
        } else {
            let value = opening.message.sealed.as_ref().map(|s| s.value.clone()).unwrap_or_default();
            let sealed = match content {
                Ok((Content { text: Some(text), action, reply, voice, .. }, seal)) => {
                    let message = &mut opening.message;
                    message.text = text;
                    if action {
                        message.kind = MessageKind::Action;
                    }
                    message.reply_to = reply;
                    message.voice = voice.filter(|v| !v.is_empty() && v.len() <= super::receive::MAX_VOICE);
                    Sealed { seal, value: String::new() }
                }
                Ok(_) => Sealed { seal: Seal::Broken, value },
                Err(seal) => Sealed { seal, value },
            };
            self.show_opened(opening, sealed);
        }
        if telling {
            self.noticed(&key, at);
        }
        if !self.is_reading(&key) {
            self.changes.bots = true;
            self.pump(&key);
        }
    }

    fn show_opened(&mut self, opening: Opening, sealed: Sealed) {
        let Opening { key, mut message, live, saved, .. } = opening;
        let unchanged = saved && message.sealed.as_ref().is_some_and(|before| before.seal == sealed.seal);
        if unchanged {
            return;
        }
        let readable = sealed.seal.is_open();
        message.sealed = Some(Arc::new(sealed));
        // An own message whose fate was unclear did arrive after all.
        if message.own
            && readable
            && let Some(buffer) = self.buffers.get_mut(&key)
            && let Some(at) = buffer.unconfirmed(&message.text, &[Delivery::Sending, Delivery::Unknown])
            && message.time >= buffer.messages[at].time - 120_000
        {
            buffer.messages.remove(at);
        }
        // Somebody may have deleted it meanwhile.
        let Some(buffer) = self.buffers.get_mut(&key) else { return };
        let before = buffer.calling();
        if let Some(line) = buffer.messages.iter_mut().find(|m| m.id == message.id) {
            message.reactions.clone_from(&line.reactions);
            message.bookmark = line.bookmark;
            *line = Arc::new(message.clone());
        } else if live {
            return;
        }
        let message = Arc::new(message);
        self.changes.store.push(if saved {
            StoreOp::Unseal { key: key.clone(), message: Arc::clone(&message) }
        } else {
            StoreOp::Save { key: key.clone(), message: Arc::clone(&message) }
        });
        self.changes.messages.insert(key.clone());
        self.recount(&key);
        if live && let Some(buffer) = self.buffers.get(&key) {
            let direct = buffer.kind == BufferKind::Direct;
            let counts = message.time > buffer.read && !message.own;
            let hidden = self.is_ignored(&message.nick, message.account.as_deref());
            if counts && !hidden && (direct || buffer.calling() > before) {
                let conversation = buffer.name.clone();
                self.tell(Notice::Mentioned { direct, conversation, message, key });
            }
        }
    }

    fn on_open_reaction(&mut self, opening: Opening, content: Result<(Content, Seal), Seal>) {
        match content {
            Ok((Content { text: None, reply: Some(msgid), react, unreact, .. }, _)) => {
                for (emoji, on) in [(react, true), (unreact, false)] {
                    if let Some(emoji) = emoji {
                        self.apply_reaction(&opening.key, &msgid, &emoji, &opening.message.nick, on);
                    }
                }
            }
            Err(Seal::Unknown) => {
                self.secrets.locked_reactions.push_back(opening);
                if self.secrets.locked_reactions.len() > MAX_LOCKED {
                    self.secrets.locked_reactions.pop_front();
                }
            }
            _ => {}
        }
    }

    /// The server has an own encrypted message: what it says is known here.
    /// The worker notes its id, so that a copy of it is recognised.
    pub(super) fn confirm_sealed(&mut self, key: &str, id: i64, echo: ChatMessage) {
        let Some(own) = self.buffers.get(key).and_then(|b| b.messages.iter().find(|m| m.id == id)).cloned()
        else {
            return;
        };
        if let Some(sealed) = &echo.sealed {
            let sealed = Box::new(self.sealed_of(key, &echo, &sealed.value));
            self.changes.secrets.push(Request::Open { id: self.next_id(), sealed, live: false });
        }
        let confirmed = ChatMessage {
            kind: own.kind,
            text: own.text.clone(),
            reply_to: own.reply_to.clone(),
            voice: own.voice.clone(),
            sealed: Some(Arc::new(Sealed { seal: Seal::Verified, value: String::new() })),
            ..echo
        };
        self.confirm(key, id, confirmed);
    }

    // --- the worker ---

    /// The server says something about keys on its own.
    pub(super) fn on_keys(&mut self, message: &Message) {
        match message.param(0) {
            "CHANGED" => {
                let account = self.fold(message.param(1));
                self.changes.secrets.push(Request::Changed { account });
            }
            "WAITING" => self.changes.secrets.push(Request::Receive),
            _ => {}
        }
    }

    /// Sends lines about keys; the last of them gets the answer.
    pub fn ask_keys(&mut self, id: u64, mut lines: Vec<Message>) {
        let Some(last) = lines.pop().filter(|_| self.can_ask()) else {
            self.changes.keys.push((id, None));
            return;
        };
        let Some(last) = self.label(Asked::Keys(id), last) else {
            self.changes.keys.push((id, None));
            return;
        };
        for line in lines.iter().chain([&last]) {
            self.send_patiently(line);
        }
    }

    pub(super) fn on_keys_answer(&mut self, id: u64, answer: &[Message]) {
        // What was wrong with a piece says more than that the whole is.
        let mut all = std::mem::take(&mut self.link.facts.trouble);
        all.extend_from_slice(answer);
        self.changes.keys.push((id, Some(all)));
    }

    /// Asks about keys, or does something with them.
    pub(super) fn key_question(&mut self, question: KeyQuestion) {
        let question = match question {
            KeyQuestion::Readers { conversation, .. } => {
                let key = self.fold(&conversation);
                let (mut accounts, mut without) = (Vec::new(), Vec::new());
                if self.buffers.get(&key).is_some_and(|b| b.kind == BufferKind::Direct) {
                    accounts.extend(self.peer_of(&key));
                    if accounts.is_empty() && !self.link.facts.looked.contains_key(&key) {
                        self.look_up(&key);
                    }
                } else {
                    accounts = self.member_accounts(&key).unwrap_or_default();
                    let members = self.buffers.get(&key).into_iter().flat_map(|b| b.members.values());
                    let none = members.filter(|m| m.account.is_none() && !self.is_me(&m.nick));
                    without.extend(none.map(|m| m.nick.clone()));
                }
                if self.secrets.standing.status != KeyStatus::Ready {
                    self.answer(Answer::Readers {
                        conversation,
                        readers: Vec::new(),
                        without,
                        complete: false,
                    });
                    return;
                }
                KeyQuestion::Readers { conversation, accounts, without }
            }
            KeyQuestion::Safety { account } => KeyQuestion::Safety { account: self.fold(&account) },
            KeyQuestion::Trust { account, public, verified } => {
                KeyQuestion::Trust { account: self.fold(&account), public, verified }
            }
            question => question,
        };
        self.changes.secrets.push(Request::Ask(question));
    }

    /// Takes what the worker says.
    pub(crate) fn on_reply(&mut self, reply: Reply) {
        match reply {
            Reply::Standing(standing) => {
                if self.phase != Phase::Online || self.policy() == "off" || self.account.is_none() {
                    return;
                }
                if standing.waiting > self.secrets.standing.waiting {
                    self.tell(Notice::DeviceWaits);
                }
                // Encrypted on another device: here, too.
                let known = self.memory().cloned().unwrap_or_default();
                let new: Vec<String> =
                    standing.places.iter().filter(|p| !known.places.contains_key(*p)).cloned().collect();
                if !new.is_empty() {
                    self.remember(|memory| memory.places.extend(new.into_iter().map(|place| (place, 0))));
                }
                self.secrets.standing = standing;
                self.changes.network = true;
                self.changes.buffers = true;
                self.changes.bots = true;
                self.pump_all();
            }
            Reply::Sealed { id, value } => self.on_sealed(id, value),
            Reply::Opened { id, opened } => self.on_opened(id, opened),
            Reply::Joined => self.reopen_all(),
            Reply::HasKeys { account, yes: Some(yes) } => {
                let found = yes.then(|| account.clone());
                self.found_account(&account, found);
            }
            Reply::HasKeys { account, yes: None } => {
                self.link.facts.looking.remove(&account);
                self.give_up(&account, "undecided");
            }
            Reply::Answer(answer) => self.answer(answer),
        }
    }
}
