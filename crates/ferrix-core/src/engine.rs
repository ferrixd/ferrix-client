//! Runs the networks: connections, sessions and the database.
//!
//! Everything happens in one task, so that there are no locks. Only reading
//! from and writing to the connections is done by others.

pub(crate) mod cache;
mod enroll;
mod files;
mod io;
mod secrets;

pub use enroll::{Enroll, Enrolled, Terms};
pub use files::{Fetched, FileProblem, Purpose, Source, UploadView, Want};

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::AtomicI64;
use std::thread;
use std::time::Duration;

use ferrix_auth::{Credentials, Method, Secret};
use ferrix_files::{Kind, Link};
use ferrix_irc::{Message, format, time};
use ferrix_network::{
    Backoff, Check, ClientCertificate, Endpoint, Fingerprint, Proxy, ProxyLogin, TlsInfo, TlsPolicy,
};
use ferrix_settings::{ProxyKind, Settings};
use ferrix_storage::{Arrangement, Bookmark, ChatMessage, Has, Hit, Query, Searched, StorageError, Store};
use tokio::sync::{mpsc, oneshot};
use tokio::time::{Instant, sleep_until};

use crate::answer::{Act, Answer, Outcome, Question};
use crate::bots::{Call, Offer, Workflow};
use crate::buffer::{BufferKind, IDLE_WINDOW, Member};
use crate::config::{NetworkConfig, Problem, Route};
use crate::input::Input;
use crate::passkey::{self, KeyHolder, KeyProblem, Made, Make, OwnKeys};
use crate::people::Profile;
use crate::secrets::{Reply, Request, Secrecy, Standing};
use crate::session::{
    Arrange, CallAct, Identity, Notice, Options, Outgoing, Phase, Session, StoreOp, Subscription,
};

/// Changes are collected for this long, so that a burst of messages is drawn
/// once.
const FLUSH_DELAY: Duration = Duration::from_millis(12);

/// The longest time from the connection to the end of the registration.
const REGISTRATION: Duration = Duration::from_secs(60);

/// A connection that lasted this long was a good one.
const STABLE: Duration = Duration::from_secs(60);

/// How long the end of the program waits for the connections.
const GOODBYE: Duration = Duration::from_secs(2);

/// Tor needs more time than other ways.
const TOR_LIMIT: Duration = Duration::from_secs(60);

/// The password of the proxy, among the secrets.
const PROXY: &str = "proxy";

/// What is known about encrypted conversations, among the keys.
const MEMORY: &str = "memory";

const PAGE: usize = 100;
const MAX_HITS: usize = 200;

/// Names a conversation among all networks.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct BufferId {
    pub network: i64,
    pub key: String,
}

/// What to do with the client certificate of a network.
#[derive(Debug, Clone, Default)]
pub enum Certify {
    #[default]
    Keep,
    Make,
    Use(ClientCertificate),
    Remove,
}

/// What an interface can ask for.
#[derive(Debug)]
pub enum Command {
    /// Finds out where the way to a network ends.
    Diagnose(i64),
    /// Looks which version of Ferrix is the newest. This asks GitHub, where
    /// Ferrix is made, and never happens without the person.
    Newest,
    AddNetwork {
        config: NetworkConfig,
        password: Secret,
        channels: Vec<String>,
        certificate: Certify,
    },
    /// Without a password, the old one stays.
    UpdateNetwork {
        id: i64,
        config: NetworkConfig,
        password: Option<Secret>,
        certificate: Certify,
    },
    /// The password of the proxy in the settings.
    ProxyPassword(Secret),
    /// Deletes the messages on this device, in one conversation or in all.
    ForgetMessages(Option<BufferId>),
    RemoveNetwork(i64),
    Connect(i64),
    Disconnect(i64),
    /// The person compared the fingerprint and wants this certificate.
    AcceptCertificate {
        id: i64,
        fingerprint: Fingerprint,
    },
    Open(Option<BufferId>),
    LoadOlder(BufferId),
    Input {
        buffer: BufferId,
        input: Input,
        reply_to: Option<String>,
    },
    Close(BufferId),
    Retry {
        buffer: BufferId,
        id: i64,
    },
    Discard {
        buffer: BufferId,
        id: i64,
    },
    React {
        buffer: BufferId,
        msgid: String,
        emoji: String,
        on: bool,
    },
    Redact {
        buffer: BufferId,
        msgid: String,
    },
    Typing {
        buffer: BufferId,
        active: bool,
    },
    MarkRead(BufferId),
    Draft {
        buffer: BufferId,
        text: String,
    },
    Search(String),
    /// Looks for what belongs into the inbox.
    Browse(Browse),
    /// Asks for the messages of a conversation with files.
    Gallery(BufferId),
    /// Asks how many bytes of fetched files are on this device, and deletes
    /// them before if `clear` is set.
    Shelf {
        clear: bool,
    },
    /// Puts a conversation where the person wants it.
    Arrange {
        buffer: BufferId,
        arrange: Arrange,
    },
    /// Makes a message a bookmark, or none any more.
    Bookmark {
        buffer: BufferId,
        id: i64,
        bookmark: Option<Bookmark>,
    },
    /// Does something in a channel.
    Channel {
        buffer: BufferId,
        act: Act,
    },
    Ask {
        network: i64,
        question: Question,
    },
    /// The person starts to type a command: bots are asked for theirs.
    WantCommands(BufferId),
    CallBot {
        buffer: BufferId,
        call: Call,
    },
    /// Says to a bot what to do with its work.
    TellBot {
        network: i64,
        workflow: u64,
        action: String,
        step: Option<String>,
        text: Option<String>,
    },
    /// Encrypts a file and uploads it. Its link is sent once it is there.
    Upload {
        source: Source,
        purpose: Purpose,
    },
    RetryUpload(u64),
    CancelUpload(u64),
    /// Fetches what a link leads to, and decrypts it.
    Fetch {
        network: i64,
        link: String,
        want: Want,
    },
    /// Makes an account, or a new password, on the server in `config`.
    Enroll {
        config: NetworkConfig,
        step: Enroll,
    },
    /// The device that makes and uses passkeys.
    UseKey(KeyHolder),
    /// Does something with a call.
    Call {
        network: i64,
        act: CallAct,
    },
    /// Where a server pushes messages to while this device is away.
    Push {
        network: i64,
        to: Option<Subscription>,
    },
    Settings(Box<Settings>),
}

/// Messages of all networks that the person may want to see together.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Browse {
    /// Those that name them.
    Mentions,
    Bookmarks,
}

/// A network to show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetworkView {
    pub id: i64,
    pub name: String,
    pub config: NetworkConfig,
    pub phase: Phase,
    pub nick: String,
    pub account: Option<String>,
    /// `None` while there is no connection, or one without TLS.
    pub tls: Option<TlsInfo>,
    pub problem: Option<Problem>,
    /// The client certificate of this device, if there is one.
    pub certificate: Option<Fingerprint>,
    /// Whether the way goes through a proxy.
    pub proxied: bool,
    /// The capabilities in use.
    pub caps: Vec<String>,
    /// Why the person is away, if they are.
    pub away: Option<String>,
    /// Whether this person is an operator of the server now.
    pub staff: bool,
    /// Whether the login came from a passkey, and there is no password here.
    pub passwordless: bool,
    /// The commands this person may use, if the server tells.
    pub commands: Vec<String>,
    /// Where files can be uploaded to.
    pub files: Option<String>,
    /// The address of a picture for the network, which the server names.
    pub icon: Option<String>,
    /// How far the encryption of messages is.
    pub keys: Standing,
    /// The key with which the server would push, if it can.
    pub push_key: Option<String>,
    /// Whether it pushes to this device.
    pub pushed: bool,
}

/// A conversation to show in a list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BufferView {
    pub id: BufferId,
    pub name: String,
    pub kind: BufferKind,
    pub topic: String,
    pub joined: bool,
    pub unread: usize,
    pub mentions: usize,
    /// Whether the other person is there, if that is known.
    pub online: Option<bool>,
    pub away: bool,
    pub secrecy: Secrecy,
    pub place: Arrangement,
    /// Whether it is silent now.
    pub muted: bool,
    /// The newest message that somebody wrote.
    pub last: Option<Arc<ChatMessage>>,
}

/// What has changed.
#[derive(Debug, Clone)]
pub enum Update {
    /// The device slept, or is in another network now.
    Woke {
        slept: bool,
    },
    /// What came of [`Command::Diagnose`].
    Diagnosis {
        network: i64,
        checks: Vec<Check>,
    },
    /// What came of [`Command::Newest`]: the version, such as `1.2.3`, or
    /// nothing if there is none yet; or why nobody knows.
    Newest(Result<Option<String>, String>),
    Networks(Vec<NetworkView>),
    /// The conversations of all networks, ordered by network, kind and name.
    Buffers(Vec<BufferView>),
    /// A conversation is on the screen now; the draft belongs to it.
    Opened {
        buffer: BufferId,
        draft: String,
    },
    /// The messages of the open conversation. Those that have not changed are
    /// the same [`Arc`] as before.
    Messages {
        buffer: BufferId,
        messages: Vec<Arc<ChatMessage>>,
        complete: bool,
    },
    Members {
        buffer: BufferId,
        members: Vec<Member>,
        /// Whether this person is an operator of the channel.
        operator: bool,
    },
    Typing {
        buffer: BufferId,
        nicks: Vec<String>,
    },
    Found {
        query: String,
        hits: Vec<Hit>,
    },
    /// The newest messages with files, the newest first.
    Gallery {
        buffer: BufferId,
        messages: Vec<ChatMessage>,
    },
    Shelf {
        bytes: i64,
    },
    Browsed {
        what: Browse,
        hits: Vec<Hit>,
    },
    /// The person wanted to be reminded of this message now.
    Reminder(Hit),
    Notice {
        network: i64,
        notice: Notice,
    },
    Answer {
        network: i64,
        answer: Answer,
    },
    /// The profiles in the network of the open conversation, by nickname as
    /// `mapping` folds it.
    Profiles {
        network: i64,
        mapping: ferrix_irc::CaseMapping,
        profiles: BTreeMap<String, Arc<Profile>>,
    },
    /// What the bots in the open conversation can do, and what they are at.
    Bots {
        buffer: BufferId,
        offers: Vec<Offer>,
        workflows: Vec<Workflow>,
    },
    Enrolled {
        host: String,
        result: Enrolled,
    },
    /// The uploads that are on their way, or did not get through.
    Uploads(Vec<UploadView>),
    Fetched {
        link: String,
        want: Want,
        result: Result<Fetched, FileProblem>,
    },
    /// The new picture of this person is on the server. It is not in the
    /// profile yet.
    FaceReady {
        network: i64,
        link: String,
    },
    /// The calls of the networks that have any.
    Calls(Vec<(i64, ferrix_calls::View)>),
    /// The database does not work; new messages may not be saved.
    StorageFailed(String),
}

/// The running engine. It ends when this is dropped.
#[derive(Debug)]
pub struct Engine {
    commands: Option<mpsc::UnboundedSender<Command>>,
    media: Option<ferrix_calls::Media>,
    thread: Option<thread::JoinHandle<()>>,
}

impl Engine {
    /// Starts the engine and connects the networks.
    ///
    /// # Errors
    ///
    /// The system gives no thread.
    pub fn start(
        store: Store,
        settings: Settings,
    ) -> std::io::Result<(Self, mpsc::UnboundedReceiver<Update>)> {
        Self::start_with(store, settings, true)
    }

    /// Like [`Engine::start`], for a store that does not last: takes no part
    /// in encrypted messages, because every start would be another device.
    ///
    /// # Errors
    ///
    /// The system gives no thread.
    pub fn start_without_keys(
        store: Store,
        settings: Settings,
    ) -> std::io::Result<(Self, mpsc::UnboundedReceiver<Update>)> {
        Self::start_with(store, settings, false)
    }

    fn start_with(
        store: Store,
        settings: Settings,
        keys: bool,
    ) -> std::io::Result<(Self, mpsc::UnboundedReceiver<Update>)> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("ferrix-io")
            .enable_all()
            .build()?;
        let (control, media) = {
            let _inside = runtime.enter();
            ferrix_calls::start()
        };
        let (commands, from_ui) = mpsc::unbounded_channel();
        let (to_ui, updates) = mpsc::unbounded_channel();
        let thread = thread::Builder::new().name("ferrix-engine".into()).spawn(move || {
            runtime.block_on(async move {
                match State::new(store, settings, keys, control, to_ui.clone()) {
                    Ok(state) => state.run(from_ui).await,
                    Err(error) => {
                        let _ = to_ui.send(Update::StorageFailed(error.to_string()));
                    }
                }
            });
            runtime.shutdown_background();
        })?;
        Ok((Self { commands: Some(commands), media: Some(media), thread: Some(thread) }, updates))
    }

    /// Sound and pictures of calls, for whoever has the codecs. Only the first
    /// one who asks gets it.
    pub const fn take_media(&mut self) -> Option<ferrix_calls::Media> {
        self.media.take()
    }

    /// Asks for something. Nothing happens when the engine has failed.
    pub fn send(&self, command: Command) {
        if let Some(commands) = &self.commands {
            let _ = commands.send(command);
        }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.commands = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

struct Network {
    config: NetworkConfig,
    password: Secret,
    certificate: Option<ClientCertificate>,
    /// A certificate that the account is to forget.
    unwanted: Option<String>,
    /// The way of the connection, or of the next one.
    proxy: Option<Proxy>,
    session: Session,
    /// Whether the person wants to be connected.
    wanted: bool,
    /// Tells the events of this connection from those of earlier ones.
    generation: u64,
    lines: Option<mpsc::UnboundedSender<Outgoing>>,
    /// Where the connection goes, after STS.
    endpoint: Option<(String, u16)>,
    tls: Option<TlsInfo>,
    problem: Option<Problem>,
    /// The TLS port that the server named, until the policy is saved.
    upgrade: Option<u16>,
    /// Encrypts for the account that is logged in.
    worker: Option<secrets::Worker>,
    backoff: Backoff,
    since: Instant,
    retry_at: Option<Instant>,
}

/// Ticks so far apart, in milliseconds, mean that the device slept.
const ASLEEP: i64 = 20_000;
/// How often Ferrix looks whether it is in another network.
const LOOK_AROUND: Duration = Duration::from_secs(5);

/// What the transport of calls says next.
async fn heard(transport: &mut Option<ferrix_calls::Control>) -> Option<ferrix_calls::Event> {
    transport.as_mut()?.next().await
}

struct State {
    /// When the last tick was, in the time of the clock on the wall.
    ticked: i64,
    /// Where this device is in the network, and when it was looked up.
    place: ferrix_network::Whereabouts,
    looked: Instant,
    store: Store,
    settings: Settings,
    proxy_password: Secret,
    /// Keeps the ways through Tor apart from those of other programs, and of
    /// other starts.
    isolation: String,
    ids: Arc<AtomicI64>,
    networks: BTreeMap<i64, Network>,
    open: Option<BufferId>,
    updates: mpsc::UnboundedSender<Update>,
    events: mpsc::Sender<io::Event>,
    from_io: Option<mpsc::Receiver<io::Event>>,
    /// The last search, and what was found for it so far.
    search: (String, Vec<Hit>),
    /// When the next reminder is due.
    remind_at: Option<i64>,
    generation: u64,
    files: files::Files,
    from_files: Option<mpsc::UnboundedReceiver<files::Event>>,
    from_workers: Option<mpsc::UnboundedReceiver<secrets::Event>>,
    workers: mpsc::UnboundedSender<secrets::Event>,
    /// What workers asked the server.
    questions: HashMap<u64, oneshot::Sender<Vec<Message>>>,
    asked: u64,
    /// What the device with passkeys did, for which network.
    from_key: Option<mpsc::UnboundedReceiver<(i64, Result<Made, KeyProblem>)>>,
    key_events: mpsc::UnboundedSender<(i64, Result<Made, KeyProblem>)>,
    key: Option<KeyHolder>,
    /// Whether to take part in encrypted messages.
    keys: bool,
    /// Moves sound and pictures, for the network of the call.
    transport: Option<ferrix_calls::Control>,
    calling: Option<i64>,
    /// What the interface knows of the calls.
    calls: Vec<(i64, ferrix_calls::View)>,
    // What to tell the interface with the next flush.
    dirty: HashSet<Dirty>,
    flush_at: Option<Instant>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Dirty {
    Networks,
    Buffers,
    Messages,
    Members,
    Typing,
    Profiles,
    Bots,
    Uploads,
    Calls,
}

fn options(settings: &Settings, keys: bool, calls: bool) -> Options {
    let privacy = &settings.privacy;
    Options {
        typing: privacy.typing_indicators,
        sync_read: privacy.sync_read_markers,
        keys,
        calls,
        callers: settings.calls.from,
        encrypt_calls: settings.calls.encrypted,
    }
}

fn identity(config: &NetworkConfig, password: &Secret) -> Identity {
    // These say by themselves who it is.
    let alone = matches!(config.method, Method::External | Method::Token);
    let credentials = (alone || !config.account.is_empty()).then(|| Credentials {
        account: config.account.clone(),
        password: password.clone(),
        method: config.method,
    });
    Identity { nick: config.nick.clone(), realname: config.realname.clone(), credentials }
}

/// What is missing for the login that is set up. Trying without it would only
/// count as a failed login.
fn lacking(network: &Network) -> Option<Problem> {
    let config = &network.config;
    match config.method {
        Method::External => network.certificate.is_none().then_some(Problem::CertificateMissing),
        Method::Token => network.password.is_empty().then_some(Problem::PasswordMissing),
        _ if config.account.is_empty() => None,
        _ => network.password.is_empty().then_some(Problem::PasswordMissing),
    }
}

/// The most messages with files that are shown at once.
const GALLERY: usize = 300;

/// The files that a text leads to.
fn kinds(text: &str) -> impl Iterator<Item = Kind> {
    format::links(text)
        .into_iter()
        .filter_map(|link| Link::parse(&link).map(|link| link.kind).or_else(|| Kind::of_address(&link)))
}

/// Whether a text has the files that are looked for.
fn has_all(query: &Query, text: &str) -> bool {
    let wanted = |has: &&Has| !matches!(has, Has::Link | Has::Reaction);
    if !query.has.iter().any(|has| wanted(&has)) {
        return true;
    }
    let kinds: Vec<Kind> = kinds(text).collect();
    query.has.iter().filter(wanted).all(|has| match has {
        Has::Image => kinds.contains(&Kind::Image),
        Has::Video => kinds.contains(&Kind::Video),
        Has::Audio => kinds.contains(&Kind::Audio),
        _ => !kinds.is_empty(),
    })
}

impl State {
    fn new(
        store: Store,
        settings: Settings,
        keys: bool,
        transport: ferrix_calls::Control,
        updates: mpsc::UnboundedSender<Update>,
    ) -> Result<Self, StorageError> {
        let days = i64::from(settings.storage.history_retention_days);
        if days > 0 {
            store.prune(time::now() - days * 86_400_000)?;
        }
        let ids = Arc::new(AtomicI64::new(store.next_id()?));
        let (events, from_io) = mpsc::channel(64);
        let (files, from_files) = files::Files::new(cache::Shelf::new(&store));
        let (workers, from_workers) = mpsc::unbounded_channel();
        let (key_events, from_key) = mpsc::unbounded_channel();
        let remind_at = store.next_reminder()?;
        let proxy_password = store.secret(PROXY)?.map(|it| Secret::new(it.as_str())).unwrap_or_default();
        let mut random = [0; 12];
        if let Err(error) = aws_lc_rs::rand::fill(&mut random) {
            tracing::error!("no random numbers: {error}");
        }
        let mut state = Self {
            ticked: time::now(),
            place: ferrix_network::whereabouts(),
            looked: Instant::now(),
            store,
            settings,
            proxy_password,
            isolation: random.iter().map(|byte| format!("{byte:02x}")).collect(),
            ids,
            networks: BTreeMap::new(),
            open: None,
            updates,
            events,
            from_io: Some(from_io),
            search: Default::default(),
            remind_at,
            generation: 0,
            files,
            from_files: Some(from_files),
            from_workers: Some(from_workers),
            workers,
            questions: HashMap::new(),
            asked: 0,
            from_key: Some(from_key),
            key_events,
            key: None,
            keys,
            transport: Some(transport),
            calling: None,
            calls: Vec::new(),
            dirty: HashSet::from([Dirty::Networks, Dirty::Buffers]),
            flush_at: Some(Instant::now()),
        };
        for (id, config, password) in state.store.networks::<NetworkConfig>()? {
            let connect = config.autoconnect;
            state.load(id, config, Secret::new(password.as_str()))?;
            if connect {
                state.connect(id);
            }
        }
        state.tidy_shelf()?;
        Ok(state)
    }

    fn load(&mut self, id: i64, config: NetworkConfig, password: Secret) -> Result<(), StorageError> {
        let way = self.way(id, &config);
        let certificate =
            self.store.certificate(id)?.and_then(|pem| match ClientCertificate::from_pem(pem) {
                Ok(certificate) => Some(certificate),
                Err(error) => {
                    tracing::error!("a saved client certificate: {error}");
                    None
                }
            });
        let mut session = Session::new(
            identity(&config, &password),
            options(&self.settings, self.keys, matches!(way, Ok(None))),
            Arc::clone(&self.ids),
        );
        for (key, saved) in self.store.buffers(id)? {
            let messages = self.store.messages(id, &key, None, IDLE_WINDOW)?;
            let unsent = self.store.outbox(id, &key)?;
            session.restore(&key, saved, messages, unsent);
        }
        session.restore_ignored(self.store.ignored(id)?);
        for (account, memory) in self.store.key_of_all(id, MEMORY)? {
            session.restore_memory(&account, &memory);
        }
        let max = Duration::from_secs(self.settings.network.reconnect_max_delay_seconds);
        let network = Network {
            config,
            password,
            certificate,
            unwanted: None,
            proxy: way.ok().flatten(),
            session,
            wanted: false,
            generation: 0,
            lines: None,
            endpoint: None,
            tls: None,
            problem: None,
            upgrade: None,
            worker: None,
            backoff: Backoff::new(Duration::from_secs(2), max),
            since: Instant::now(),
            retry_at: None,
        };
        self.networks.insert(id, network);
        Ok(())
    }

    async fn run(mut self, mut commands: mpsc::UnboundedReceiver<Command>) {
        let Some(mut from_key) = self.from_key.take() else { return };
        let (Some(mut from_io), Some(mut from_files), Some(mut from_workers)) =
            (self.from_io.take(), self.from_files.take(), self.from_workers.take())
        else {
            return;
        };
        let mut tick = tokio::time::interval(Duration::from_secs(1));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            let flush_at = self.flush_at;
            tokio::select! {
                command = commands.recv() => match command {
                    Some(command) => {
                        if let Err(error) = self.command(command) {
                            self.storage_failed(&error);
                        }
                    }
                    None => break,
                },
                Some(event) = from_io.recv() => self.event(event),
                Some(event) = from_files.recv() => self.file_event(event),
                Some(event) = from_workers.recv() => self.worker_event(event),
                Some((id, made)) = from_key.recv() => {
                    if let Some(network) = self.networks.get_mut(&id) {
                        network.session.passkey_made(made);
                        self.collect(id);
                    }
                }
                Some(event) = heard(&mut self.transport) => self.call_event(event),
                () = sleep_until(flush_at.unwrap_or_else(Instant::now)), if flush_at.is_some() => self.flush(),
                _ = tick.tick() => self.tick(),
            }
        }
        let ids: Vec<i64> = self.networks.keys().copied().collect();
        for id in ids {
            self.end_call(id);
            self.hang_up(id);
        }
        // The connections end once they have said goodbye, and with them the
        // last sender.
        drop(self);
        let goodbyes = async { while from_io.recv().await.is_some() {} };
        let _ = tokio::time::timeout(GOODBYE, goodbyes).await;
    }

    fn storage_failed(&self, error: &StorageError) {
        tracing::error!("database: {error}");
        let _ = self.updates.send(Update::StorageFailed(error.to_string()));
    }

    fn touch(&mut self, dirty: Dirty) {
        self.dirty.insert(dirty);
        self.flush_at.get_or_insert_with(|| Instant::now() + FLUSH_DELAY);
    }

    fn session(&mut self, id: &BufferId) -> Option<&mut Session> {
        self.networks.get_mut(&id.network).map(|network| &mut network.session)
    }

    // --- commands ---

    fn command(&mut self, command: Command) -> Result<(), StorageError> {
        let network = match command {
            Command::AddNetwork { config, password, channels, certificate } => {
                let id = self.store.add_network(&config, password.expose())?;
                self.certify(id, certificate)?;
                for name in channels {
                    let key = ferrix_irc::CaseMapping::default().fold(&name);
                    self.store.save_buffer(id, &key, &name)?;
                }
                self.load(id, config, password)?;
                self.touch(Dirty::Buffers);
                self.connect(id);
                id
            }
            Command::UpdateNetwork { id, config, password, certificate } => {
                self.certify(id, certificate)?;
                let Some(network) = self.networks.get_mut(&id) else { return Ok(()) };
                if let Some(password) = password {
                    network.password = password;
                }
                self.store.update_network(id, &config, network.password.expose())?;
                network.session.set_identity(identity(&config, &network.password));
                network.config = config;
                network.upgrade = None;
                self.hang_up(id);
                self.connect(id);
                id
            }
            Command::ProxyPassword(password) => {
                self.store.set_secret(PROXY, password.expose())?;
                self.proxy_password = password;
                self.take_other_ways();
                return Ok(());
            }
            Command::ForgetMessages(only) => {
                self.store.forget_messages(only.as_ref().map(|id| (id.network, id.key.as_str())))?;
                let of = |id: i64| only.as_ref().is_none_or(|only| only.network == id);
                let networks: Vec<i64> = self.networks.keys().copied().filter(|id| of(*id)).collect();
                for id in networks {
                    if let Some(network) = self.networks.get_mut(&id) {
                        let keys = network.session.buffers().map(|(key, _)| key.to_owned());
                        let keys = keys.filter(|key| only.as_ref().is_none_or(|only| only.key == *key));
                        for key in keys.collect::<Vec<_>>() {
                            network.session.forget_messages(&key);
                        }
                    }
                    self.collect(id);
                }
                self.search = Default::default();
                self.remind_at = self.store.next_reminder()?;
                // What belongs to which conversation is not written down.
                self.forget_files()?;
                return Ok(());
            }
            Command::RemoveNetwork(id) => {
                self.end_call(id);
                if let Some(network) = self.networks.get_mut(&id) {
                    network.session.set_push(None);
                }
                self.collect(id);
                // Its keys go with it: nobody should encrypt for it any more.
                if let Some(network) = self.networks.get(&id)
                    && let (Some(lines), Some(device)) = (&network.lines, network.session.key_device())
                    && let Ok(line) = Message::new("KEYS", ["REMOVE", device]).to_line()
                {
                    let _ = lines.send(Outgoing { line, cost: 1.0, ..Outgoing::default() });
                }
                self.hang_up(id);
                self.networks.remove(&id);
                self.store.remove_network(id)?;
                self.open = self.open.take().filter(|open| open.network != id);
                self.touch(Dirty::Networks);
                self.touch(Dirty::Buffers);
                return Ok(());
            }
            Command::Connect(id) => {
                self.hang_up(id);
                self.connect(id);
                id
            }
            Command::Disconnect(id) => {
                self.end_call(id);
                self.hang_up(id);
                id
            }
            Command::AcceptCertificate { id, fingerprint } => {
                let Some(network) = self.networks.get(&id) else { return Ok(()) };
                let config = NetworkConfig { pin: Some(fingerprint), ..network.config.clone() };
                let certificate = Certify::Keep;
                return self.command(Command::UpdateNetwork { id, config, password: None, certificate });
            }
            Command::Open(buffer) => {
                if let Some(previous) = self.open.take()
                    && let Some(session) = self.session(&previous)
                {
                    session.open(None);
                }
                let Some(id) = buffer else { return Ok(()) };
                let Some(session) = self.session(&id) else { return Ok(()) };
                let Some(draft) = session.buffer(&id.key).map(|b| b.draft.clone()) else { return Ok(()) };
                session.open(Some(&id.key));
                let network = id.network;
                let _ = self.updates.send(Update::Opened { buffer: id.clone(), draft });
                self.open = Some(id);
                // Switching should not wait for anything.
                self.dirty.extend([
                    Dirty::Messages,
                    Dirty::Members,
                    Dirty::Typing,
                    Dirty::Profiles,
                    Dirty::Bots,
                ]);
                self.flush();
                network
            }
            Command::LoadOlder(id) => {
                let Some(before) = self.session(&id).map(|s| s.oldest(&id.key)) else { return Ok(()) };
                let messages = self.store.messages(id.network, &id.key, before, PAGE)?;
                if let Some(session) = self.session(&id) {
                    session.add_older(&id.key, messages);
                }
                id.network
            }
            Command::Input { buffer, input, reply_to } => {
                if let Some(session) = self.session(&buffer) {
                    session.input(&buffer.key, input, reply_to.as_deref());
                }
                buffer.network
            }
            Command::Close(id) => {
                if let Some(session) = self.session(&id) {
                    session.close(&id.key, "");
                }
                id.network
            }
            Command::Retry { buffer, id } => {
                if let Some(session) = self.session(&buffer) {
                    session.retry(&buffer.key, id);
                }
                buffer.network
            }
            Command::Discard { buffer, id } => {
                if let Some(session) = self.session(&buffer) {
                    session.discard(&buffer.key, id);
                }
                buffer.network
            }
            Command::React { buffer, msgid, emoji, on } => {
                if let Some(session) = self.session(&buffer) {
                    session.react(&buffer.key, &msgid, &emoji, on);
                }
                buffer.network
            }
            Command::Redact { buffer, msgid } => {
                if let Some(session) = self.session(&buffer) {
                    session.redact(&buffer.key, &msgid);
                }
                buffer.network
            }
            Command::Typing { buffer, active } => {
                if let Some(session) = self.session(&buffer) {
                    session.set_typing(&buffer.key, active);
                }
                buffer.network
            }
            Command::MarkRead(id) => {
                if let Some(session) = self.session(&id) {
                    session.mark_read(&id.key);
                }
                id.network
            }
            Command::Draft { buffer, text } => {
                self.store.set_draft(buffer.network, &buffer.key, &text)?;
                if let Some(session) = self.session(&buffer) {
                    session.set_draft(&buffer.key, &text);
                }
                return Ok(());
            }
            Command::Search(query) => {
                let parsed = Query::parse(&query);
                let hits = self.look_for(&parsed)?;
                let ids: Vec<i64> = self.networks.keys().copied().collect();
                if !self.settings.privacy.local_search {
                    for network in self.networks.values_mut() {
                        if parsed.wants_server(&network.name()) {
                            network.session.search(&query, &parsed);
                        }
                    }
                }
                self.search = (query.clone(), hits.clone());
                let _ = self.updates.send(Update::Found { query, hits });
                for id in ids {
                    self.collect(id);
                }
                return Ok(());
            }
            Command::Gallery(buffer) => {
                let fits = |message: &ChatMessage| kinds(&message.text).next().is_some();
                let messages = self.store.with_links(buffer.network, &buffer.key, fits, GALLERY)?;
                let _ = self.updates.send(Update::Gallery { buffer, messages });
                return Ok(());
            }
            Command::Shelf { clear } => {
                if clear {
                    self.forget_files()?;
                }
                let bytes = self.store.shelf()?.1;
                let _ = self.updates.send(Update::Shelf { bytes });
                return Ok(());
            }
            Command::Browse(what) => {
                let query = match what {
                    Browse::Mentions => Query { mention: true, ..Query::default() },
                    Browse::Bookmarks => Query { bookmarked: true, ..Query::default() },
                };
                let hits = self.look_for(&query)?;
                let _ = self.updates.send(Update::Browsed { what, hits });
                return Ok(());
            }
            Command::Arrange { buffer, arrange } => {
                if let Some(session) = self.session(&buffer) {
                    session.arrange(&buffer.key, arrange);
                }
                buffer.network
            }
            Command::Bookmark { buffer, id, bookmark } => {
                let bookmark = if let Some(wanted) = bookmark {
                    self.store.bookmark(id, wanted.remind)?.then_some(wanted)
                } else {
                    self.store.remove_bookmark(id)?;
                    None
                };
                self.remind_at = self.store.next_reminder()?;
                if let Some(session) = self.session(&buffer) {
                    session.set_bookmark(&buffer.key, id, bookmark);
                }
                buffer.network
            }
            Command::Channel { buffer, act } => {
                if let Some(session) = self.session(&buffer) {
                    session.act(&buffer.key, act);
                }
                buffer.network
            }
            Command::Ask { network: id, mut question } => {
                if !self.prepare_certificate(id, &mut question)? {
                    return Ok(());
                }
                if let Some(network) = self.networks.get_mut(&id) {
                    network.session.question(question);
                }
                id
            }
            Command::WantCommands(id) => {
                if let Some(session) = self.session(&id) {
                    session.want_commands(&id.key, time::now());
                }
                id.network
            }
            Command::CallBot { buffer, call } => {
                if let Some(session) = self.session(&buffer) {
                    session.call_bot(&buffer.key, call);
                }
                buffer.network
            }
            Command::TellBot { network: id, workflow, action, step, text } => {
                if let Some(network) = self.networks.get_mut(&id) {
                    network.session.tell_bot(workflow, &action, step.as_deref(), text.as_deref());
                }
                id
            }
            Command::Upload { source, purpose } => {
                self.upload(source, purpose);
                return Ok(());
            }
            Command::RetryUpload(id) => {
                self.start_upload(id);
                return Ok(());
            }
            Command::CancelUpload(id) => {
                self.cancel_upload(id);
                return Ok(());
            }
            Command::Fetch { network, link, want } => {
                self.fetch(network, link, want);
                return Ok(());
            }
            Command::Enroll { config, step } => {
                let updates = self.updates.clone();
                let host = config.host.clone();
                let key = if step.own() { Some(self.own_keys()) } else { self.key.clone() };
                // It is no network yet, and its way is one of its own.
                match self.endpoint(0, &config, None) {
                    Ok(endpoint) => {
                        let limit = self.limit(endpoint.proxy.as_ref());
                        tokio::spawn(async move {
                            let result = enroll::run(endpoint, limit, step, key).await;
                            let _ = updates.send(Update::Enrolled { host, result });
                        });
                    }
                    Err(problem) => {
                        let _ = updates.send(Update::Enrolled { host, result: Enrolled::Failed(problem) });
                    }
                }
                return Ok(());
            }
            Command::UseKey(key) => {
                self.key = Some(key);
                return Ok(());
            }
            Command::Call { network: id, act } => {
                if act.begins() {
                    let others: Vec<i64> =
                        self.networks.keys().copied().filter(|other| *other != id).collect();
                    others.into_iter().for_each(|other| self.end_call(other));
                }
                if let Some(network) = self.networks.get_mut(&id) {
                    network.session.call(act);
                }
                id
            }
            Command::Push { network: id, to } => {
                if let Some(network) = self.networks.get_mut(&id) {
                    network.session.set_push(to);
                }
                id
            }
            Command::Diagnose(id) => {
                self.diagnose(id);
                return Ok(());
            }
            Command::Newest => {
                self.look_for_newest();
                return Ok(());
            }
            Command::Settings(settings) => {
                self.settings = *settings;
                let max = Duration::from_secs(self.settings.network.reconnect_max_delay_seconds);
                for network in self.networks.values_mut() {
                    network.session.set_options(options(&self.settings, self.keys, network.proxy.is_none()));
                    network.backoff = Backoff::new(Duration::from_secs(2), max);
                }
                let ids: Vec<i64> = self.networks.keys().copied().collect();
                ids.into_iter().for_each(|id| self.collect(id));
                self.take_other_ways();
                self.trim_shelf()?;
                return Ok(());
            }
        };
        self.collect(network);
        Ok(())
    }

    // --- connections ---

    /// The way for what belongs to no network.
    fn global_way(&self) -> Result<Option<Proxy>, Problem> {
        if self.settings.network.proxy.kind == ProxyKind::None { Ok(None) } else { self.proxy(0).map(Some) }
    }

    /// The proxy for a network, or `None` for the direct way.
    fn way(&self, id: i64, config: &NetworkConfig) -> Result<Option<Proxy>, Problem> {
        let proxy = &self.settings.network.proxy;
        let set_up = proxy.kind != ProxyKind::None;
        let wanted = match config.route {
            Route::Default => set_up && proxy.all,
            Route::Direct => false,
            Route::Proxy if set_up => true,
            Route::Proxy => return Err(Problem::NeedsProxy),
        };
        // No proxy reaches what is on this device.
        if !wanted || ferrix_network::is_here(&config.host) {
            return Ok(None);
        }
        self.proxy(id).map(Some)
    }

    fn proxy(&self, id: i64) -> Result<Proxy, Problem> {
        let proxy = &self.settings.network.proxy;
        let (host, port) = proxy.place().ok_or(Problem::NeedsProxy)?;
        let login = match proxy.kind {
            ProxyKind::Tor => ProxyLogin::Isolated(format!("{}-{id}", self.isolation)),
            _ if proxy.user.is_empty() => ProxyLogin::None,
            _ => ProxyLogin::Password {
                user: proxy.user.clone(),
                password: self.proxy_password.expose().to_owned().into(),
            },
        };
        Ok(Proxy { host: host.to_owned(), port, login })
    }

    /// How long to wait for a connection that goes this way.
    fn limit(&self, proxy: Option<&Proxy>) -> Duration {
        let limit = Duration::from_secs(self.settings.network.connection_timeout_seconds);
        match proxy {
            Some(Proxy { login: ProxyLogin::Isolated(_), .. }) => limit.max(TOR_LIMIT),
            _ => limit,
        }
    }

    /// Connects those networks anew whose way is another one now. What is
    /// meant to be hidden must not stay on the old one.
    fn take_other_ways(&mut self) {
        let ids: Vec<i64> = self.networks.keys().copied().collect();
        for id in ids {
            let Some(network) = self.networks.get(&id) else { continue };
            let way = self.way(id, &network.config);
            if way.as_ref().is_ok_and(|way| *way == network.proxy) {
                continue;
            }
            let wanted = network.wanted || network.problem == Some(Problem::NeedsProxy);
            if let Some(network) = self.networks.get_mut(&id) {
                network.proxy = way.ok().flatten();
                let calls = network.proxy.is_none();
                network.session.set_options(options(&self.settings, self.keys, calls));
            }
            if wanted {
                self.end_call(id);
                self.hang_up(id);
                self.connect(id);
            }
            self.touch(Dirty::Networks);
        }
    }

    /// Changes the client certificate in the database, and here.
    fn certify(&mut self, id: i64, change: Certify) -> Result<(), StorageError> {
        let certificate = match change {
            Certify::Keep => return Ok(()),
            Certify::Remove => None,
            Certify::Use(certificate) => Some(certificate),
            Certify::Make => match ClientCertificate::make() {
                Ok(certificate) => Some(certificate),
                Err(error) => {
                    tracing::error!("{error}");
                    return Ok(());
                }
            },
        };
        self.store.set_certificate(id, certificate.as_ref().map(ClientCertificate::expose))?;
        if let Some(network) = self.networks.get_mut(&id) {
            network.certificate = certificate;
        }
        self.touch(Dirty::Networks);
        Ok(())
    }

    /// Fills in what only the engine knows of a question about certificates.
    /// Returns whether it can be asked.
    fn prepare_certificate(&mut self, id: i64, question: &mut Question) -> Result<bool, StorageError> {
        let own = |state: &Self| {
            let certificate = state.networks.get(&id)?.certificate.as_ref()?;
            Some(certificate.fingerprint().to_string())
        };
        match question {
            Question::AddCertificate { fingerprint } => {
                if own(self).is_none() {
                    self.certify(id, Certify::Make)?;
                }
                let Some(own) = own(self) else {
                    let outcome = Outcome::Refused { code: "NO_CERTIFICATE".into(), text: String::new() };
                    let answer = Answer::Done { what: "certificate-added", outcome };
                    let _ = self.updates.send(Update::Answer { network: id, answer });
                    return Ok(false);
                };
                *fingerprint = own;
            }
            Question::RemoveCertificate { fingerprint } => {
                if let Some(network) = self.networks.get_mut(&id) {
                    network.unwanted = Some(fingerprint.clone());
                }
            }
            _ => {}
        }
        Ok(true)
    }

    /// The account has a certificate more or less: this device logs in
    /// another way from now on.
    fn certificate_changed(&mut self, id: i64, added: bool) -> Result<(), StorageError> {
        let Some(network) = self.networks.get_mut(&id) else { return Ok(()) };
        if added {
            network.config.method = Method::External;
        } else {
            let plain = |text: &str| text.replace(':', "").to_ascii_lowercase();
            let own = network.certificate.as_ref().map(|own| plain(&own.fingerprint().to_string()));
            if network.unwanted.take().map(|unwanted| plain(&unwanted)) != own || own.is_none() {
                return Ok(());
            }
            if network.config.method == Method::External {
                network.config.method = Method::Auto;
            }
            self.certify(id, Certify::Remove)?;
        }
        let Some(network) = self.networks.get_mut(&id) else { return Ok(()) };
        network.session.set_identity(identity(&network.config, &network.password));
        self.store.update_network(id, &network.config, network.password.expose())?;
        self.touch(Dirty::Networks);
        Ok(())
    }

    /// Where to connect to. A host that promised TLS is never contacted
    /// without it.
    fn endpoint(&self, id: i64, config: &NetworkConfig, upgrade: Option<u16>) -> Result<Endpoint, Problem> {
        let proxy = self.way(id, config)?;
        let web = Some(config.web.trim()).filter(|path| !path.is_empty()).map(str::to_owned);
        let (mut tls, mut port) = (config.tls || web.is_some(), config.port);
        if !tls {
            let promised = self.store.sts(&config.host, time::now()).unwrap_or_else(|error| {
                self.storage_failed(&error);
                None
            });
            if let Some(secure) = promised.or(upgrade) {
                (tls, port) = (true, secure);
            } else if !self.settings.security.allow_plaintext {
                return Err(Problem::PlaintextForbidden);
            }
        }
        let policy = tls.then(|| TlsPolicy {
            minimum: self.settings.security.minimum_tls_version,
            post_quantum: self.settings.security.post_quantum,
            pin: config.pin,
            ca_file: config.ca_file.clone(),
            client_certificate: self.networks.get(&id).and_then(|network| network.certificate.clone()),
        });
        Ok(Endpoint { host: config.host.clone(), port, tls: policy, proxy, web })
    }

    fn connect(&mut self, id: i64) {
        self.touch(Dirty::Networks);
        let Some(network) = self.networks.get(&id) else { return };
        let lacks = lacking(network);
        let endpoint = self.endpoint(id, &network.config, network.upgrade);
        let endpoint = lacks.map_or(endpoint, Err);
        self.generation += 1;
        let Some(network) = self.networks.get_mut(&id) else { return };
        network.generation = self.generation;
        network.wanted = true;
        network.retry_at = None;
        network.tls = None;
        network.since = Instant::now();
        let endpoint = match endpoint {
            Ok(endpoint) => endpoint,
            Err(problem) => {
                self.down(id, problem);
                return;
            }
        };
        network.drop_link(Phase::Connecting);
        network.proxy.clone_from(&endpoint.proxy);
        network.session.set_options(options(&self.settings, self.keys, endpoint.proxy.is_none()));
        network.endpoint = endpoint.tls.is_some().then(|| (endpoint.host.clone(), endpoint.port));
        let (lines, to_send) = mpsc::unbounded_channel();
        network.lines = Some(lines);
        let limit = self.limit(endpoint.proxy.as_ref());
        let source = io::Source { network: id, generation: self.generation, events: self.events.clone() };
        tokio::spawn(io::run(source, endpoint, limit, to_send));
    }

    /// Ends the connection because the person wants it.
    fn hang_up(&mut self, id: i64) {
        let Some(network) = self.networks.get_mut(&id) else { return };
        if let Some(lines) = network.lines.take() {
            let _ = lines.send(Outgoing { line: "QUIT\r\n".to_owned(), ..Outgoing::default() });
        }
        network.generation = 0;
        network.wanted = false;
        network.retry_at = None;
        network.problem = None;
        network.tls = None;
        network.drop_link(Phase::Offline);
        self.collect(id);
    }

    /// The connection is gone, or there was none.
    fn down(&mut self, id: i64, problem: Problem) {
        let Some(network) = self.networks.get_mut(&id) else { return };
        network.lines = None;
        network.generation = 0;
        network.tls = None;
        if network.session.phase == Phase::Online && network.since.elapsed() > STABLE {
            network.backoff.reset();
        }
        if problem.is_permanent() {
            network.wanted = false;
            network.drop_link(Phase::Offline);
        } else {
            network.retry_at = Some(Instant::now() + network.backoff.next_delay());
            network.drop_link(Phase::Waiting);
        }
        network.problem = Some(problem);
        self.collect(id);
    }

    fn event(&mut self, event: io::Event) {
        let id = event.network;
        let Some(network) = self.networks.get_mut(&id) else { return };
        if network.generation != event.generation {
            return;
        }
        match event.what {
            io::What::Connected(tls) => {
                // The server needs no more time because the way was long.
                network.since = Instant::now();
                network.session.connected(tls.is_some());
                network.tls = tls;
                self.collect(id);
            }
            io::What::Lines(lines) => {
                for line in lines {
                    network.session.receive(&line);
                }
                self.collect(id);
            }
            io::What::Closed(problem) => {
                let said = network.session.last_error().map(str::to_owned);
                self.down(id, said.map_or(problem, Problem::Lost));
            }
        }
    }

    /// Searches on this device.
    fn look_for(&self, query: &Query) -> Result<Vec<Hit>, StorageError> {
        let searched = |(id, network): (&i64, &Network)| Searched {
            id: *id,
            name: network.name(),
            nick: network.session.nick.clone(),
        };
        let networks: Vec<Searched> = self.networks.iter().map(searched).collect();
        self.store.search(query, &networks, |message| has_all(query, &message.text), MAX_HITS)
    }

    /// Tells the person what they wanted to be reminded of.
    fn remind(&mut self) -> Result<(), StorageError> {
        let now = time::now();
        if self.remind_at.is_none_or(|at| at > now) {
            return Ok(());
        }
        for hit in self.store.due_reminders(now)? {
            if let Some(network) = self.networks.get_mut(&hit.network) {
                let bookmark = Some(Bookmark { remind: None });
                network.session.set_bookmark(&hit.buffer, hit.message.id, bookmark);
                self.collect(hit.network);
            }
            let _ = self.updates.send(Update::Reminder(hit));
        }
        self.remind_at = self.store.next_reminder()?;
        Ok(())
    }

    /// Goes the way to a network as Ferrix would, and tells how it went.
    fn diagnose(&self, id: i64) {
        let Some(network) = self.networks.get(&id) else { return };
        let updates = self.updates.clone();
        match self.endpoint(id, &network.config, network.upgrade) {
            Ok(endpoint) => {
                let limit = self.limit(endpoint.proxy.as_ref());
                tokio::spawn(async move {
                    let checks = ferrix_network::diagnose(&endpoint, limit).await;
                    let _ = updates.send(Update::Diagnosis { network: id, checks });
                });
            }
            // The problem of the network says why already.
            Err(_) => {
                let _ = updates.send(Update::Diagnosis { network: id, checks: Vec::new() });
            }
        }
    }

    /// Doubts all connections when the device slept or changed its network:
    /// nobody tells that they are dead.
    fn look_around(&mut self) {
        let now = time::now();
        let slept = now - self.ticked > ASLEEP;
        self.ticked = now;
        let place = if slept || self.looked.elapsed() > LOOK_AROUND {
            self.looked = Instant::now();
            ferrix_network::whereabouts()
        } else {
            self.place
        };
        // Without any network, there is nothing to try.
        let moved = place != self.place && place != (None, None);
        self.place = place;
        if !slept && !moved {
            return;
        }
        for network in self.networks.values_mut() {
            network.backoff.reset();
            if let Some(at) = &mut network.retry_at {
                // A network needs a moment after the device woke up.
                *at = (*at).min(Instant::now() + Duration::from_secs(1));
            }
            if let Some(lines) = &network.lines
                && network.session.phase == Phase::Online
            {
                let line = "PING ferrix\r\n".to_owned();
                let _ = lines.send(Outgoing { line, probe: true, ..Outgoing::default() });
            }
        }
        let _ = self.updates.send(Update::Woke { slept });
    }

    fn tick(&mut self) {
        self.look_around();
        if let Err(error) = self.remind() {
            self.storage_failed(&error);
        }
        let now = Instant::now();
        let ids: Vec<i64> = self.networks.keys().copied().collect();
        for id in ids {
            let Some(network) = self.networks.get_mut(&id) else { continue };
            network.session.tick(time::now());
            let registering = matches!(
                network.session.phase,
                Phase::Negotiating | Phase::Authenticating | Phase::Registering
            );
            if network.wanted && network.retry_at.is_some_and(|at| at <= now) {
                self.connect(id);
            } else if registering && network.since.elapsed() > REGISTRATION {
                self.down(id, Problem::Timeout);
            } else {
                self.collect(id);
            }
        }
    }

    // --- changes ---

    /// Passes on what a session wants to send, save and show.
    fn collect(&mut self, id: i64) {
        let Some(network) = self.networks.get_mut(&id) else { return };
        let changes = network.session.take_changes();
        if let Some(lines) = &network.lines {
            for line in network.session.take_output() {
                let _ = lines.send(line);
            }
        }
        if network.session.phase == Phase::Online {
            network.problem = None;
        }
        if let (Some(seconds), Some((host, port))) = (changes.sts_duration, &network.endpoint) {
            let until = time::now().saturating_add(i64::try_from(seconds).unwrap_or(0).saturating_mul(1000));
            if let Err(error) = self.store.set_sts(host, *port, until) {
                self.storage_failed(&error);
            }
        }
        if let Err(error) = self.save(id, changes.store) {
            self.storage_failed(&error);
        }
        for (question, answer) in changes.keys {
            if let (Some(reply), Some(answer)) = (self.questions.remove(&question), answer) {
                let _ = reply.send(answer);
            }
        }
        if changes.calls {
            self.calls_changed(id, changes.orders);
        }
        for request in changes.secrets {
            self.encrypt(id, request);
        }
        let is_open = |keys: &std::collections::BTreeSet<String>| {
            self.open.as_ref().is_some_and(|open| open.network == id && keys.contains(&open.key))
        };
        let dirty = [
            (changes.network, Dirty::Networks),
            // They show their newest message.
            (changes.buffers || !changes.messages.is_empty(), Dirty::Buffers),
            (is_open(&changes.messages), Dirty::Messages),
            (is_open(&changes.members), Dirty::Members),
            (is_open(&changes.typing), Dirty::Typing),
            (self.is_shown(id) && changes.profiles, Dirty::Profiles),
            (self.is_shown(id) && (changes.bots || is_open(&changes.members)), Dirty::Bots),
        ];
        for (_, what) in dirty.into_iter().filter(|(on, _)| *on) {
            self.touch(what);
        }
        for notice in changes.notices {
            let _ = self.updates.send(Update::Notice { network: id, notice });
        }
        for mut answer in changes.answers {
            if let Answer::Passkeys { passkeys: Some(passkeys) } = &mut answer {
                let own = self.store.passkeys();
                for key in passkeys {
                    key.here = passkey::decode(&key.id).is_some_and(|id| own.has(&id).unwrap_or(false));
                }
            }
            if let Answer::Done { what, outcome: Outcome::Done { .. } } = &answer
                && let Some(added) = match *what {
                    "certificate-added" => Some(true),
                    "certificate-removed" => Some(false),
                    _ => None,
                }
                && let Err(error) = self.certificate_changed(id, added)
            {
                self.storage_failed(&error);
            }
            let _ = self.updates.send(Update::Answer { network: id, answer });
        }
        if let Some((query, hits)) = changes.found
            && let Err(error) = self.found(id, &query, hits)
        {
            self.storage_failed(&error);
        }
        if changes.password.is_some() || changes.account_deleted {
            self.account_changed(id, changes.password);
        }
        for lost in &changes.lost_passkeys {
            if let Err(error) = self.store.passkeys().remove(lost) {
                self.storage_failed(&error);
            }
        }
        if let Some(make) = changes.passkey {
            self.make_passkey(id, make);
        }
        if let Some(key) = changes.show {
            self.show(BufferId { network: id, key });
        }
        if let Some(port) = changes.upgrade {
            tracing::info!("the server wants TLS on port {port}");
            if let Some(network) = self.networks.get_mut(&id) {
                network.upgrade = Some(port);
                network.lines = None;
            }
            self.connect(id);
        } else if let Some(problem) = changes.fatal {
            self.down(id, problem);
        }
    }

    /// Gives work to the worker of a network.
    fn encrypt(&mut self, id: i64, request: Request) {
        let Some(network) = self.networks.get_mut(&id) else { return };
        if let Request::Start { account } = &request
            && network.worker.as_ref().is_none_or(|worker| worker.account != *account)
        {
            self.asked += 1;
            network.worker = Some(secrets::Worker::start(
                (id, self.asked),
                account.clone(),
                network.session.casemapping(),
                self.store.keys(id, account),
                self.settings.storage.history_retention_days,
                self.workers.clone(),
            ));
        }
        if let Some(worker) = &network.worker {
            worker.send(request);
        } else if let Request::Open { id: message, .. } = request {
            // Nobody is logged in: it stays closed.
            let opened = ferrix_e2ee::Opened::Locked { why: ferrix_e2ee::Locked::Unknown, group: None };
            network.session.on_reply(Reply::Opened { id: message, opened });
            self.collect(id);
        }
    }

    fn worker_event(&mut self, event: secrets::Event) {
        let Some(network) = self.networks.get_mut(&event.network) else { return };
        if network.worker.as_ref().is_none_or(|worker| worker.number != event.worker) {
            return;
        }
        match event.what {
            secrets::What::Reply(reply) => network.session.on_reply(reply),
            secrets::What::Keys(lines, reply) => {
                self.asked += 1;
                self.questions.insert(self.asked, reply);
                network.session.ask_keys(self.asked, lines);
            }
        }
        self.collect(event.network);
    }

    /// Carries out the orders of a call, and tells the other networks of it.
    fn calls_changed(&mut self, id: i64, orders: Vec<ferrix_calls::Order>) {
        for order in orders {
            if matches!(order, ferrix_calls::Order::Begin { .. }) {
                self.calling = Some(id);
            }
            if self.calling == Some(id)
                && let Some(transport) = &mut self.transport
            {
                transport.order(order);
            }
        }
        let caller = self.networks.iter().find(|(_, network)| network.session.in_call()).map(|(id, _)| *id);
        for (id, network) in &mut self.networks {
            network.session.set_busy(caller.is_some_and(|caller| caller != *id));
        }
        self.touch(Dirty::Calls);
    }

    fn call_event(&mut self, event: ferrix_calls::Event) {
        let Some(id) = self.calling else { return };
        if let Some(network) = self.networks.get_mut(&id) {
            network.session.call_event(event);
        }
        self.collect(id);
    }

    /// Ends the call in this network, if there is one.
    fn end_call(&mut self, id: i64) {
        if let Some(network) = self.networks.get_mut(&id)
            && network.session.in_call()
        {
            network.session.call(CallAct::HangUp);
            self.collect(id);
        }
    }

    fn is_shown(&self, network: i64) -> bool {
        self.open.as_ref().is_some_and(|open| open.network == network)
    }

    /// Adds what a server found to what was found here.
    fn found(
        &mut self,
        network: i64,
        query: &str,
        hits: Vec<(String, ChatMessage)>,
    ) -> Result<(), StorageError> {
        if self.search.0 != query || hits.is_empty() {
            return Ok(());
        }
        for (buffer, mut message) in hits {
            let known = self.search.1.iter().any(|hit| {
                hit.network == network && hit.buffer == buffer && hit.message.msgid == message.msgid
            });
            if known || message.msgid.is_none() {
                continue;
            }
            if let Some(msgid) = &message.msgid
                && let Some(id) = self.store.id_of(network, &buffer, msgid)?
            {
                message.id = id;
            }
            self.search.1.push(Hit { network, buffer, message });
        }
        self.search.1.sort_by_key(|hit| std::cmp::Reverse((hit.message.time, hit.message.id)));
        self.search.1.truncate(MAX_HITS);
        let _ = self.updates.send(Update::Found { query: query.to_owned(), hits: self.search.1.clone() });
        Ok(())
    }

    fn own_keys(&self) -> KeyHolder {
        KeyHolder(Arc::new(OwnKeys(self.store.passkeys())))
    }

    /// Lets the device make a passkey, which waits for the person.
    fn make_passkey(&self, id: i64, make: Make) {
        let events = self.key_events.clone();
        let key = if make.own { Some(self.own_keys()) } else { self.key.clone() };
        tokio::task::spawn_blocking(move || {
            let made = key.map_or_else(|| Err(KeyProblem::new("NO_KEY")), |key| key.0.make(&make));
            let _ = events.send((id, made));
        });
    }

    /// The account has a new password, or is gone.
    fn account_changed(&mut self, id: i64, password: Option<Secret>) {
        let Some(network) = self.networks.get_mut(&id) else { return };
        if let Some(password) = password {
            network.password = password;
        } else {
            network.config.account.clear();
            network.config.method = Method::Auto;
            network.password = Secret::default();
        }
        network.session.set_identity(identity(&network.config, &network.password));
        let saved = self.store.update_network(id, &network.config, network.password.expose());
        if let Err(error) = saved {
            self.storage_failed(&error);
        }
        self.touch(Dirty::Networks);
    }

    /// Opens a conversation that the person asked for. A channel exists only
    /// once the server lets them in.
    fn show(&mut self, id: BufferId) {
        if self.session(&id).is_some_and(|s| s.buffer(&id.key).is_some()) {
            if let Err(error) = self.command(Command::Open(Some(id))) {
                self.storage_failed(&error);
            }
        } else {
            self.waiting_to_show(id);
        }
    }

    fn waiting_to_show(&mut self, id: BufferId) {
        if let Some(network) = self.networks.get_mut(&id.network) {
            network.session.show_when_joined(&id.key);
        }
    }

    fn save(&mut self, id: i64, ops: Vec<StoreOp>) -> Result<(), StorageError> {
        let mut messages: Vec<(String, Arc<ChatMessage>)> = Vec::new();
        for op in ops {
            if let StoreOp::Save { key, message } = op {
                messages.push((key, message));
                continue;
            }
            // The order matters: a reaction needs its message.
            self.save_messages(id, &mut messages)?;
            match op {
                StoreOp::Save { .. } => {}
                StoreOp::Buffer { key, name } => {
                    self.store.save_buffer(id, &key, &name)?;
                    let earlier = self.store.messages(id, &key, None, IDLE_WINDOW)?;
                    if let Some(network) = self.networks.get_mut(&id) {
                        network.session.adopt(&key, earlier);
                    }
                }
                StoreOp::Forget { key } => {
                    self.store.forget_buffer(id, &key)?;
                    self.store.set_outbox(id, &key, [])?;
                }
                StoreOp::Arrange { key, place } => self.store.arrange(id, &key, &place)?,
                StoreOp::Outbox { key, messages } => {
                    self.store.set_outbox(id, &key, messages.iter().map(|message| &**message))?;
                }
                StoreOp::Rename { from, to, name } => self.store.rename_buffer(id, &from, &to, &name)?,
                StoreOp::Redact { key, msgid } => self.store.redact(id, &key, &msgid)?,
                StoreOp::React { key, msgid, emoji, nick, on } => {
                    self.store.react(id, &key, &msgid, &emoji, &nick, on)?;
                }
                StoreOp::ChannelKey { key, channel_key } => {
                    self.store.set_channel_key(id, &key, channel_key.as_deref())?;
                }
                StoreOp::Unseal { key, message } => self.store.unseal(id, &key, &message)?,
                StoreOp::Memory { account, value } => {
                    self.store.keys(id, &account).write([(MEMORY.to_owned(), Some(value))])?;
                }
                StoreOp::Ignored { people } => self.store.set_ignored(id, &people)?,
                StoreOp::Read { key, time } => self.store.set_read(id, &key, time)?,
            }
        }
        self.save_messages(id, &mut messages)
    }

    fn save_messages(
        &mut self,
        id: i64,
        messages: &mut Vec<(String, Arc<ChatMessage>)>,
    ) -> Result<(), StorageError> {
        if !messages.is_empty() {
            self.store.save_messages(id, messages.iter().map(|(key, m)| (key.as_str(), &**m)))?;
            messages.clear();
        }
        Ok(())
    }

    /// Tells the interface what has changed.
    fn flush(&mut self) {
        self.flush_at = None;
        let dirty = std::mem::take(&mut self.dirty);
        let send = |update| {
            let _ = self.updates.send(update);
        };
        if dirty.contains(&Dirty::Networks) {
            send(Update::Networks(self.networks.iter().map(|(id, network)| network.view(*id)).collect()));
        }
        if dirty.contains(&Dirty::Buffers) {
            send(Update::Buffers(self.buffer_views()));
        }
        if dirty.contains(&Dirty::Uploads) {
            send(Update::Uploads(self.files.views()));
        }
        if dirty.contains(&Dirty::Calls) {
            let views = self.networks.iter().map(|(id, network)| (*id, network.session.calls()));
            let views: Vec<_> = views.filter(|(_, view)| view.available || view.active.is_some()).collect();
            if views != self.calls {
                self.calls.clone_from(&views);
                send(Update::Calls(views));
            }
        }
        let Some(open) = &self.open else { return };
        let Some(session) = self.networks.get(&open.network).map(|n| &n.session) else { return };
        let Some(buffer) = session.buffer(&open.key) else { return };
        if dirty.contains(&Dirty::Messages) {
            send(Update::Messages {
                buffer: open.clone(),
                messages: session.visible(&open.key),
                complete: buffer.complete,
            });
        }
        if dirty.contains(&Dirty::Members) {
            send(Update::Members {
                buffer: open.clone(),
                members: session.members(&open.key),
                operator: session.is_operator(&open.key),
            });
        }
        if dirty.contains(&Dirty::Typing) {
            send(Update::Typing { buffer: open.clone(), nicks: session.typing(&open.key) });
        }
        if dirty.contains(&Dirty::Profiles) {
            send(Update::Profiles {
                network: open.network,
                mapping: session.casemapping(),
                profiles: session.profiles().clone(),
            });
        }
        if dirty.contains(&Dirty::Bots) {
            send(Update::Bots {
                buffer: open.clone(),
                offers: session.offers(&open.key),
                workflows: session.workflows(&open.key),
            });
        }
    }

    fn buffer_views(&self) -> Vec<BufferView> {
        let now = time::now();
        let mut views = Vec::new();
        for (&network, state) in &self.networks {
            let from = views.len();
            views.extend(state.session.buffers().map(|(key, buffer)| BufferView {
                id: BufferId { network, key: key.to_owned() },
                name: format::clean(&buffer.name),
                kind: buffer.kind,
                topic: buffer.topic.clone(),
                joined: buffer.joined,
                unread: buffer.unread,
                mentions: buffer.mentions,
                online: buffer.online,
                away: buffer.away,
                secrecy: state.session.secrecy(key),
                place: buffer.place.clone(),
                muted: buffer.is_muted(now),
                last: state.session.last(key),
            }));
            views[from..].sort_by_key(|view: &BufferView| view.kind);
        }
        views
    }
}

impl Network {
    /// The connection is gone, or there is none yet.
    fn drop_link(&mut self, phase: Phase) {
        self.session.disconnected(phase);
        if let Some(worker) = &self.worker {
            worker.disconnected();
        }
    }

    /// What the network is called here.
    fn name(&self) -> String {
        Some(self.config.name.clone())
            .filter(|name| !name.is_empty())
            .or_else(|| self.session.network_name.clone())
            .unwrap_or_else(|| self.config.host.clone())
    }

    fn view(&self, id: i64) -> NetworkView {
        NetworkView {
            id,
            name: self.name(),
            config: self.config.clone(),
            phase: self.session.phase,
            nick: self.session.nick.clone(),
            account: self.session.account.clone(),
            tls: self.tls.clone(),
            problem: self.problem.clone(),
            certificate: self.certificate.as_ref().map(ClientCertificate::fingerprint),
            proxied: self.proxy.is_some(),
            away: self.session.away.clone(),
            staff: self.session.is_staff(),
            passwordless: self.config.method == Method::Auto && passkey::is_token(&self.password),
            commands: self.session.server_commands().map(str::to_owned).collect(),
            files: self.session.file_host().map(str::to_owned),
            icon: self.session.icon().map(str::to_owned),
            keys: self.session.standing().clone(),
            push_key: self.session.push_key().map(str::to_owned),
            pushed: self.session.is_pushed(),
            caps: self.session.caps().enabled().map(str::to_owned).collect(),
        }
    }
}
