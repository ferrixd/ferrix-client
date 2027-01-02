//! One network, without any I/O.
//!
//! The conversations outlive a connection; what was negotiated does not and is
//! in [`Link`].

mod ask;
mod bots;
mod calls;
mod channel;
mod login;
mod passkey;
mod person;
mod push;
mod receive;
mod search;
mod secret;
mod send;
mod staff;

pub(crate) use ask::outcome;
pub use calls::CallAct;
pub use push::Subscription;

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};

use ferrix_auth::{Credentials, Exchange, Secret};
use ferrix_irc::{CapSet, Isupport, Message, format, time};
use ferrix_storage::{
    Arrangement, Bookmark, ChatMessage, Delivery, EventKind, Ignored, MessageKind, SavedBuffer,
};

use crate::answer::Answer;
use crate::batch::Batches;
use crate::buffer::{Buffer, BufferKind, IDLE_WINDOW, Member};
use crate::config::Problem;
use crate::passkey::Make;
use crate::people::{IgnoreList, Profile};
use crate::secrets::Request;

/// The key of the conversation with the server itself.
pub const SERVER: &str = "";

/// How far a connection is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Phase {
    #[default]
    Offline,
    /// The address is looked up, and TLS is set up.
    Connecting,
    Negotiating,
    Authenticating,
    Registering,
    /// Registered: messages can be sent.
    Online,
    /// The connection was lost, and is tried again soon.
    Waiting,
}

/// Who the person is on this network.
#[derive(Debug, Clone, Default)]
pub struct Identity {
    pub nick: String,
    pub realname: String,
    /// The login; `None` for a guest.
    pub credentials: Option<Credentials>,
}

/// Settings that change what a session sends.
#[derive(Debug, Clone, Copy)]
pub struct Options {
    pub typing: bool,
    pub sync_read: bool,
    /// Whether to take part in encrypted messages. Without a place to keep
    /// keys, every start would be another device for the account.
    pub keys: bool,
    /// Whether there may be calls at all.
    pub calls: bool,
    /// Who may call this person.
    pub callers: ferrix_settings::Callers,
    /// Whether the calls of channels are started encrypted.
    pub encrypt_calls: bool,
}

/// Something for the database.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreOp {
    Buffer {
        key: String,
        name: String,
    },
    Forget {
        key: String,
    },
    Rename {
        from: String,
        to: String,
        name: String,
    },
    Save {
        key: String,
        message: Arc<ChatMessage>,
    },
    Redact {
        key: String,
        msgid: String,
    },
    React {
        key: String,
        msgid: String,
        emoji: String,
        nick: String,
        on: bool,
    },
    Read {
        key: String,
        time: i64,
    },
    ChannelKey {
        key: String,
        channel_key: Option<String>,
    },
    Ignored {
        people: Vec<Ignored>,
    },
    Arrange {
        key: String,
        place: Arrangement,
    },
    /// All own messages of a conversation that the server never confirmed.
    Outbox {
        key: String,
        messages: Vec<Arc<ChatMessage>>,
    },
    /// An encrypted message can be read now.
    Unseal {
        key: String,
        message: Arc<ChatMessage>,
    },
    /// What is known about the encrypted conversations of an account.
    Memory {
        account: String,
        value: Vec<u8>,
    },
}

/// What to change in the arrangement of a conversation. The rest stays.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(default)]
pub struct Arrange {
    pub favorite: Option<bool>,
    /// Empty for no folder.
    pub folder: Option<String>,
    pub archived: Option<bool>,
    /// For how many minutes it is silent: 0 for not at all, less for good.
    pub mute: Option<i64>,
    /// Tell about every message.
    pub every: Option<bool>,
}

/// A short text for the person, outside of any conversation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Notice {
    /// Somebody wrote to this person, or named them, right now.
    Mentioned {
        /// The key of the conversation.
        key: String,
        conversation: String,
        direct: bool,
        message: Arc<ChatMessage>,
    },
    /// The server refused something, in its own words.
    Refused(String),
    /// Somebody wants the person to come to a channel.
    Invited {
        by: String,
        channel: String,
    },
    /// The operators say something to everybody.
    Wallops {
        by: String,
        text: String,
    },
    /// The channel needs a key, or another one.
    KeyWanted {
        channel: String,
    },
    /// There is no such ban or mute to lift.
    NotBanned {
        who: String,
        channel: String,
        mute: bool,
    },
    /// The server cannot end bans by itself.
    BanCannotEnd,
    /// Nothing was done: somebody else has the nickname now.
    SomebodyElse {
        nick: String,
    },
    Ignored {
        nick: String,
        on: bool,
    },
    /// Something happened to the bots of a channel: `requested`, `asked`,
    /// `added`, `removed`, `denied` or another code of the server.
    Bot {
        code: String,
        channel: String,
        nick: String,
        by: String,
        text: String,
    },
    /// Something was not sent, because it could not be encrypted.
    NotEncrypted {
        code: &'static str,
        who: String,
    },
    /// Encryption needs an account, and none is known for this nickname.
    NoAccount {
        nick: String,
    },
    /// Another device of the account waits to be approved.
    DeviceWaits,
    /// A call is over, or did not start.
    CallEnded {
        peer: String,
        reason: String,
    },
    /// Something went wrong or changed in a call that goes on.
    Call {
        code: String,
    },
    /// The person wants to see something: `channels`, `channel`, `ignored`
    /// or `help`. The text is what to look for.
    Show {
        what: &'static str,
        text: String,
    },
}

/// What has changed since the last look.
#[derive(Debug, Default)]
pub struct Changes {
    pub network: bool,
    pub buffers: bool,
    pub messages: BTreeSet<String>,
    pub members: BTreeSet<String>,
    pub typing: BTreeSet<String>,
    pub store: Vec<StoreOp>,
    pub notices: Vec<Notice>,
    pub answers: Vec<Answer>,
    pub profiles: bool,
    /// The commands or the work of bots.
    pub bots: bool,
    /// What the server found for a search: the key of the conversation and
    /// the message.
    pub found: Option<(String, Vec<(String, ChatMessage)>)>,
    /// The account has this password now.
    pub password: Option<Secret>,
    /// A passkey to make, for [`Session::passkey_made`].
    pub passkey: Option<Make>,
    /// The ids of passkeys that the account does not have, or not any more.
    pub lost_passkeys: Vec<Vec<u8>>,
    /// The account is gone.
    pub account_deleted: bool,
    /// A conversation the person asked for and wants to see.
    pub show: Option<String>,
    /// The connection must be closed, for this reason.
    pub fatal: Option<Problem>,
    /// The host promises TLS on this port, and the connection has none.
    pub upgrade: Option<u16>,
    /// The host promises TLS for so many seconds.
    pub sts_duration: Option<u64>,
    /// Something about calls may have changed.
    pub calls: bool,
    /// Work for the transport of calls.
    pub orders: Vec<ferrix_calls::Order>,
    /// Work for whoever encrypts.
    pub(crate) secrets: Vec<Request>,
    /// The answers to [`Session::ask_keys`]; none if the connection closed.
    pub(crate) keys: Vec<(u64, Option<Vec<Message>>)>,
}

/// A line to send, and how much of the flood limit it takes.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Outgoing {
    pub line: String,
    pub cost: f32,
    /// Long uploads of keys let everything else go first.
    pub patient: bool,
    /// The connection may be dead: without an answer soon, it is given up.
    pub probe: bool,
}

/// What belongs to one connection.
#[derive(Debug, Default)]
struct Link {
    protected: bool,
    caps: CapSet,
    /// `CAP REQ` lines without an answer.
    requests: usize,
    negotiated: bool,
    isupport: Isupport,
    batches: Batches,
    exchange: Option<Exchange>,
    logged_in: bool,
    /// Messages waiting for their echo: conversation and local id.
    pending: HashMap<String, (String, i64)>,
    labels: u64,
    /// Requests whose answers do not belong into a conversation.
    asked: HashMap<String, ask::Asked>,
    mode_names: BTreeMap<String, channel::NamedMode>,
    /// Whether the network has too many channels to list them all.
    many_channels: Option<bool>,
    /// The ids of the passkeys of the account, as far as they were listed.
    passkeys: Vec<String>,
    /// The id of the passkey that is being removed.
    leaving_passkey: Option<Vec<u8>>,
    /// The id of the one that the server is asked to take.
    added_passkey: Option<Vec<u8>>,
    /// The name for the passkey that is being made, and what it signs.
    new_passkey: Option<(String, Vec<u8>)>,
    /// Channels whose members were asked about.
    looked: BTreeSet<String>,
    facts: secret::Facts,
    /// When to ask for profiles, and whose.
    sync: Option<(i64, BTreeSet<String>)>,
    silenced: BTreeSet<String>,
    staff: staff::Staff,
    /// The commands the server lets this person use.
    commands: BTreeSet<String>,
    /// The id of the message that is being read.
    msgid: Option<String>,
    /// Whether the server has calls.
    calls: bool,
    /// Where the server was told to push to.
    pushes: Option<String>,
    /// Whether it has agreed.
    push_agreed: bool,
    nick_tries: u32,
    catch_up: HashMap<String, CatchUp>,
    /// Conversations an older page was asked for.
    older: BTreeSet<String>,
    motd: Vec<String>,
    error: Option<String>,
}

/// Loading what was missed while away, newest first.
#[derive(Debug, Clone, Copy)]
struct CatchUp {
    /// The newest message from before.
    known: i64,
    pages: u32,
}

/// One network.
#[derive(Debug)]
pub struct Session {
    identity: Identity,
    options: Options,
    ids: Arc<AtomicI64>,
    pub phase: Phase,
    pub nick: String,
    pub account: Option<String>,
    pub network_name: Option<String>,
    buffers: BTreeMap<String, Buffer>,
    /// What the database knows of the messages that were not confirmed.
    unsent: HashMap<String, Vec<(i64, Delivery)>>,
    /// The conversation on the screen.
    open: Option<String>,
    /// A channel to show as soon as the server lets the person in.
    show_joined: Option<String>,
    typing: HashMap<String, HashMap<String, i64>>,
    typing_sent: HashMap<String, i64>,
    profiles: BTreeMap<String, Arc<Profile>>,
    /// Fields that are being saved, and what went wrong so far.
    profile_saving: Option<(usize, Option<(String, String)>)>,
    /// The login token was replaced since the start.
    renewed: bool,
    ignored: IgnoreList,
    /// Why the person is away, if they are.
    pub away: Option<String>,
    bots: bots::Bots,
    secrets: secret::Secrets,
    calls: ferrix_calls::Calls,
    push: push::Push,
    /// The channel whose settings are on the screen.
    looked_at: Option<String>,
    /// The ids of messages that a search has found, by `msgid`.
    found_ids: HashMap<String, i64>,
    /// Keys of channels that are being joined.
    joining: HashMap<String, String>,
    link: Link,
    out: VecDeque<Outgoing>,
    changes: Changes,
}

impl Session {
    /// A network that is offline. `ids` gives each message its local id.
    #[must_use]
    pub fn new(identity: Identity, options: Options, ids: Arc<AtomicI64>) -> Self {
        let mut buffers = BTreeMap::new();
        buffers.insert(SERVER.to_owned(), Buffer::new("", BufferKind::Server, i64::MAX));
        let mut session = Self {
            nick: identity.nick.clone(),
            identity,
            options,
            ids,
            phase: Phase::Offline,
            account: None,
            network_name: None,
            buffers,
            unsent: HashMap::new(),
            open: None,
            show_joined: None,
            typing: HashMap::new(),
            typing_sent: HashMap::new(),
            profiles: BTreeMap::new(),
            profile_saving: None,
            renewed: false,
            ignored: IgnoreList::default(),
            away: None,
            bots: bots::Bots::default(),
            secrets: secret::Secrets::default(),
            calls: ferrix_calls::Calls::default(),
            push: push::Push::default(),
            looked_at: None,
            found_ids: HashMap::new(),
            joining: HashMap::new(),
            link: Link::default(),
            out: VecDeque::new(),
            changes: Changes::default(),
        };
        session.set_options(options);
        session
    }

    /// Brings back a conversation with its newest messages, and those that
    /// were never confirmed.
    pub fn restore(
        &mut self,
        key: &str,
        saved: SavedBuffer,
        messages: Vec<ChatMessage>,
        unsent: Vec<ChatMessage>,
    ) {
        let mut buffer = Buffer::new(&saved.name, self.kind_of(&saved.name), saved.read);
        buffer.draft = saved.draft;
        buffer.channel_key = saved.channel_key;
        buffer.store_exhausted = messages.len() < IDLE_WINDOW;
        buffer.place = saved.place;
        buffer.messages = messages.into_iter().map(Arc::new).collect();
        self.unsent.insert(key.to_owned(), unsent.iter().map(|m| (m.id, m.delivery.clone())).collect());
        unsent.into_iter().for_each(|message| buffer.insert(message));
        self.buffers.insert(key.to_owned(), buffer);
        self.recount(key);
    }

    /// Brings back who is ignored.
    pub fn restore_ignored(&mut self, people: Vec<Ignored>) {
        self.ignored = IgnoreList(people);
    }

    pub fn set_options(&mut self, options: Options) {
        self.options = options;
        self.set_call_options(calls::privacy(options.callers), options.encrypt_calls);
    }

    pub fn set_identity(&mut self, identity: Identity) {
        if self.phase != Phase::Online {
            self.nick.clone_from(&identity.nick);
        }
        self.identity = identity;
    }

    /// Everything that has changed since the last call.
    pub fn take_changes(&mut self) -> Changes {
        self.filter_notices();
        self.note_unsent();
        let mut changes = std::mem::take(&mut self.changes);
        self.drain_calls(&mut changes);
        changes
    }

    /// A conversation that is silent does not call for anybody. One in the
    /// archive comes back when it does.
    fn filter_notices(&mut self) {
        let now = time::now();
        let mut back = Vec::new();
        let buffers = &self.buffers;
        self.changes.notices.retain(|notice| {
            let Notice::Mentioned { key, .. } = notice else { return true };
            let Some(buffer) = buffers.get(key) else { return true };
            let muted = buffer.is_muted(now);
            if buffer.place.archived && !muted {
                back.push(key.clone());
            }
            !muted
        });
        for key in back {
            self.arrange(&key, Arrange { archived: Some(false), ..Arrange::default() });
        }
    }

    /// Keeps what was not confirmed for the next start.
    fn note_unsent(&mut self) {
        for op in &self.changes.store {
            if let StoreOp::Rename { from, to, .. } = op
                && let Some(moved) = self.unsent.remove(from)
            {
                self.unsent.entry(to.clone()).or_default().extend(moved);
            }
        }
        self.unsent.retain(|key, _| self.buffers.contains_key(key));
        for key in &self.changes.messages {
            let Some(buffer) = self.buffers.get(key) else { continue };
            let now: Vec<_> = buffer.unsent().map(|m| (m.id, m.delivery.clone())).collect();
            if self.unsent.get(key).map_or(&[][..], Vec::as_slice) != now {
                let messages = buffer.unsent().cloned().collect();
                self.changes.store.push(StoreOp::Outbox { key: key.clone(), messages });
                self.unsent.insert(key.clone(), now);
            }
        }
    }

    /// The lines to send.
    pub fn take_output(&mut self) -> VecDeque<Outgoing> {
        std::mem::take(&mut self.out)
    }

    /// The conversations with their keys; the one with the server first.
    pub fn buffers(&self) -> impl Iterator<Item = (&str, &Buffer)> {
        self.buffers.iter().map(|(key, buffer)| (key.as_str(), buffer))
    }

    #[must_use]
    pub fn buffer(&self, key: &str) -> Option<&Buffer> {
        self.buffers.get(key)
    }

    #[must_use]
    pub const fn caps(&self) -> &CapSet {
        &self.link.caps
    }

    #[must_use]
    pub const fn isupport(&self) -> &Isupport {
        &self.link.isupport
    }

    /// What the server said when it closed the connection.
    #[must_use]
    pub fn last_error(&self) -> Option<&str> {
        self.link.error.as_deref()
    }

    /// Who is writing in a conversation.
    #[must_use]
    pub fn typing(&self, key: &str) -> Vec<String> {
        let mut nicks: Vec<_> = self.typing.get(key).map_or(Vec::new(), |t| t.keys().cloned().collect());
        nicks.sort();
        nicks
    }

    /// The members of a channel, highest rank first.
    #[must_use]
    pub fn members(&self, key: &str) -> Vec<Member> {
        let Some(buffer) = self.buffers.get(key) else { return Vec::new() };
        let ranks = self.link.isupport.ranks();
        let rank = |member: &Member| {
            let highest = member.prefixes.chars().next();
            ranks.iter().position(|&(_, prefix)| Some(prefix) == highest).unwrap_or(ranks.len())
        };
        // The map is sorted by name, and the sort keeps that order.
        let mut members: Vec<Member> = buffer.members.values().cloned().collect();
        members.sort_by_key(rank);
        members
    }

    /// Forgets who was writing and stopped without saying so.
    pub fn tick(&mut self, now: i64) {
        for (key, nicks) in &mut self.typing {
            let before = nicks.len();
            nicks.retain(|_, until| *until > now);
            if nicks.len() < before {
                self.changes.typing.insert(key.clone());
            }
        }
        let over = |b: &Buffer| b.place.muted != 0 && !b.is_muted(now);
        let over: Vec<String> =
            self.buffers.iter().filter(|(_, b)| over(b)).map(|(k, _)| k.clone()).collect();
        for key in over {
            self.arrange(&key, Arrange { mute: Some(0), ..Arrange::default() });
        }
        self.sync_due(now);
        self.bots_tick(now);
        self.secrets_tick(now);
        self.staff_tick(now);
        self.check_calls();
        if self.calls.is_active() || self.link.calls {
            self.calls.tick(std::time::Instant::now());
            self.changes.calls = true;
        }
    }

    /// The connection is gone, or there is none yet.
    pub fn disconnected(&mut self, phase: Phase) {
        self.set_phase(phase);
        self.forget_asked();
        self.reset_bots();
        self.reset_secrets();
        if self.link.calls {
            self.calls.disconnected();
            self.changes.calls = true;
        }
        self.looked_at = None;
        self.link = Link { isupport: std::mem::take(&mut self.link.isupport), ..Link::default() };
        self.out.clear();
        self.account = None;
        for (key, buffer) in &mut self.buffers {
            buffer.joined = false;
            buffer.names = None;
            buffer.online = None;
            buffer.modes.clear();
            if !buffer.members.is_empty() {
                buffer.members.clear();
                self.changes.members.insert(key.clone());
            }
            for message in &mut buffer.messages {
                if message.delivery == Delivery::Sending {
                    Arc::make_mut(message).delivery = Delivery::Unknown;
                    self.changes.messages.insert(key.clone());
                }
            }
            if self.typing.remove(key).is_some() {
                self.changes.typing.insert(key.clone());
            }
        }
        self.changes.buffers = true;
    }

    fn set_phase(&mut self, phase: Phase) {
        self.phase = phase;
        self.changes.network = true;
    }

    fn fail(&mut self, problem: Problem) {
        self.changes.fatal.get_or_insert(problem);
    }

    fn fold(&self, name: &str) -> String {
        self.link.isupport.casemapping().fold(name)
    }

    fn is_me(&self, nick: &str) -> bool {
        self.link.isupport.casemapping().eq(nick, &self.nick)
    }

    fn kind_of(&self, name: &str) -> BufferKind {
        if name.is_empty() {
            BufferKind::Server
        } else if self.link.isupport.is_channel(name) {
            BufferKind::Channel
        } else {
            BufferKind::Direct
        }
    }

    fn next_id(&self) -> i64 {
        self.ids.fetch_add(1, Ordering::Relaxed)
    }

    /// The key of a conversation, which is created when there is none.
    fn ensure(&mut self, name: &str, read: i64) -> String {
        let key = self.fold(name);
        if !self.buffers.contains_key(&key) {
            let kind = self.kind_of(name);
            self.buffers.insert(key.clone(), Buffer::new(name, kind, read));
            if kind == BufferKind::Direct {
                self.monitor('+', &[name.to_owned()]);
            }
            self.changes.buffers = true;
            self.changes.store.push(StoreOp::Buffer { key: key.clone(), name: name.to_owned() });
        }
        key
    }

    fn recount(&mut self, key: &str) {
        let nick = self.nick.clone();
        let mapping = self.link.isupport.casemapping();
        let ignored = std::mem::take(&mut self.ignored);
        if let Some(buffer) = self.buffers.get_mut(key) {
            let before = (buffer.unread, buffer.mentions);
            let direct = buffer.kind == BufferKind::Direct;
            buffer.recount(
                |m| ignored.0.is_empty() || !ignored.has(mapping, &m.nick, m.account.as_deref()),
                |m| direct || format::mentions(&m.text, &nick),
            );
            self.changes.buffers |= before != (buffer.unread, buffer.mentions);
        }
        self.ignored = ignored;
    }

    /// Adds a line about something that happened now or at `time`.
    fn event(&mut self, key: &str, kind: EventKind, nick: &str, text: &str, time: i64) {
        let id = self.next_id();
        let open = self.open.as_deref() == Some(key);
        let msgid = self.link.msgid.clone().filter(|_| kind != EventKind::Info);
        if let Some(buffer) = self.buffers.get_mut(key) {
            if msgid.as_deref().is_some_and(|msgid| buffer.position(msgid).is_some()) {
                return;
            }
            buffer.insert(ChatMessage {
                id,
                msgid,
                time,
                nick: nick.to_owned(),
                text: text.to_owned(),
                kind: MessageKind::Event(kind),
                ..ChatMessage::default()
            });
            buffer.trim(open);
            self.changes.messages.insert(key.to_owned());
        }
    }

    fn send(&mut self, message: &Message) {
        self.send_with_cost(message, 1.0);
    }

    /// Sends something that has time.
    fn send_patiently(&mut self, message: &Message) {
        if let Ok(line) = message.to_line() {
            self.out.push_back(Outgoing { line, cost: 1.0, patient: true, probe: false });
        }
    }

    fn send_with_cost(&mut self, message: &Message, cost: f32) {
        // A message that cannot be written is a mistake of the caller or an
        // odd name; not sending it is always right.
        if let Ok(line) = message.to_line() {
            self.out.push_back(Outgoing { line, cost, ..Outgoing::default() });
        }
    }

    // --- what the person does ---

    /// Shows a conversation, or none.
    pub fn open(&mut self, key: Option<&str>) {
        if let Some(previous) = self.open.take()
            && let Some(buffer) = self.buffers.get_mut(&previous)
        {
            buffer.trim(false);
        }
        self.open = key.map(str::to_owned);
        if let Some(key) = key {
            self.look(key);
        }
    }

    /// Shows a channel once it was joined.
    pub fn show_when_joined(&mut self, key: &str) {
        self.show_joined = Some(key.to_owned());
    }

    /// The person has seen everything in a conversation.
    pub fn mark_read(&mut self, key: &str) {
        let Some(buffer) = self.buffers.get_mut(key) else { return };
        let newest = buffer.newest();
        if newest <= buffer.read || buffer.kind == BufferKind::Server {
            return;
        }
        buffer.read = newest;
        let name = buffer.name.clone();
        self.changes.store.push(StoreOp::Read { key: key.to_owned(), time: newest });
        self.recount(key);
        if self.options.sync_read && self.phase == Phase::Online && self.link.caps.has("draft/read-marker") {
            self.send(&Message::new("MARKREAD", [name, format!("timestamp={}", time::render(newest))]));
        }
    }

    pub fn set_draft(&mut self, key: &str, text: &str) {
        if let Some(buffer) = self.buffers.get_mut(key) {
            text.clone_into(&mut buffer.draft);
        }
    }

    /// Puts a conversation where the person wants it.
    pub fn arrange(&mut self, key: &str, arrange: Arrange) {
        let Some(buffer) = self.buffers.get_mut(key).filter(|b| b.kind != BufferKind::Server) else { return };
        let old = buffer.place.clone();
        let place = &mut buffer.place;
        place.favorite = arrange.favorite.unwrap_or(place.favorite);
        place.archived = arrange.archived.unwrap_or(place.archived);
        place.every = arrange.every.unwrap_or(place.every);
        if let Some(folder) = arrange.folder {
            folder.trim().clone_into(&mut place.folder);
        }
        place.muted = match arrange.mute {
            None => place.muted,
            Some(0) => 0,
            Some(minutes) if minutes < 0 => i64::MAX,
            Some(minutes) => time::now().saturating_add(minutes.saturating_mul(60_000)),
        };
        if *place != old {
            self.changes.buffers = true;
            let op = StoreOp::Arrange { key: key.to_owned(), place: place.clone() };
            self.changes.store.push(op);
        }
    }

    /// Shows that a message is a bookmark, or none any more.
    pub fn set_bookmark(&mut self, key: &str, id: i64, bookmark: Option<Bookmark>) {
        if let Some(message) =
            self.buffers.get_mut(key).and_then(|b| b.messages.iter_mut().find(|m| m.id == id))
        {
            Arc::make_mut(message).bookmark = bookmark;
            self.changes.messages.insert(key.to_owned());
        }
    }

    /// Where the older messages in the database start.
    #[must_use]
    pub fn oldest(&self, key: &str) -> Option<(i64, i64)> {
        self.buffers.get(key)?.oldest().map(|m| (m.time, m.id))
    }

    /// Adds older messages from the database, and asks the server when there
    /// are none.
    pub fn add_older(&mut self, key: &str, messages: Vec<ChatMessage>) {
        let Some(buffer) = self.buffers.get_mut(key) else { return };
        if messages.is_empty() {
            buffer.store_exhausted = true;
            self.request_older(key);
            return;
        }
        buffer.prepend(messages);
        self.changes.messages.insert(key.to_owned());
        self.reopen(key);
    }

    /// Adds what the database still has from an earlier conversation of the
    /// same name, after a new one was started.
    pub fn adopt(&mut self, key: &str, messages: Vec<ChatMessage>) {
        let Some(buffer) = self.buffers.get_mut(key) else { return };
        buffer.store_exhausted = messages.len() < IDLE_WINDOW;
        for message in messages {
            if message.msgid.as_deref().is_none_or(|id| buffer.position(id).is_none()) {
                buffer.insert(message);
                self.changes.messages.insert(key.to_owned());
            }
        }
        self.recount(key);
    }

    /// Drops the messages of a conversation. What was not sent yet stays.
    pub fn forget_messages(&mut self, key: &str) {
        let Some(buffer) = self.buffers.get_mut(key) else { return };
        buffer.messages.retain(|m| !m.delivery.is_done());
        buffer.complete = false;
        buffer.store_exhausted = true;
        self.changes.messages.insert(key.to_owned());
        self.changes.buffers = true;
        self.recount(key);
    }

    fn request_older(&mut self, key: &str) {
        let Some(buffer) = self.buffers.get(key) else { return };
        let can = self.phase == Phase::Online
            && self.link.caps.has("draft/chathistory")
            && buffer.kind != BufferKind::Server
            && !buffer.complete;
        if !can || !self.link.older.insert(key.to_owned()) {
            return;
        }
        let selector = buffer
            .messages
            .iter()
            .find(|m| {
                let known = m.msgid.as_deref().is_some_and(|id| !id.starts_with("workflow:"));
                m.delivery == Delivery::Confirmed && (known || !matches!(m.kind, MessageKind::Event(_)))
            })
            .map(|m| selector(m));
        let name = buffer.name.clone();
        let limit = self.page_size();
        self.send(&match selector {
            Some(selector) => Message::new("CHATHISTORY", ["BEFORE".into(), name, selector, limit]),
            None => Message::new("CHATHISTORY", ["LATEST".into(), name, "*".into(), limit]),
        });
    }

    /// How the network compares names.
    #[must_use]
    pub fn casemapping(&self) -> ferrix_irc::CaseMapping {
        self.link.isupport.casemapping()
    }

    /// The commands of the server that this person can use, if it tells.
    pub fn server_commands(&self) -> impl Iterator<Item = &str> {
        self.link.commands.iter().map(String::as_str)
    }

    /// Asks to be told when somebody comes or goes (`MONITOR`).
    fn monitor(&mut self, sign: char, nicks: &[String]) {
        if self.phase != Phase::Online || self.link.isupport.get("MONITOR").is_none() {
            return;
        }
        for some in nicks.chunks(10) {
            self.send(&Message::new("MONITOR", [sign.to_string(), some.join(",")]));
        }
    }

    fn page_size(&self) -> String {
        self.link.isupport.history_limit().unwrap_or(100).min(100).to_string()
    }
}

/// Names a message in a `CHATHISTORY` request. The id is better than the time,
/// which several messages can share.
fn selector(message: &ChatMessage) -> String {
    match &message.msgid {
        Some(msgid) => format!("msgid={msgid}"),
        None => format!("timestamp={}", time::render(message.time)),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::panic)]
mod staff_tests;
#[cfg(test)]
mod tests;
