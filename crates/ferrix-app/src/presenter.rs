//! Turns what the engine reports into what the interface shows.
//!
//! This knows nothing of Qt. It runs in a thread of its own, so that a flood
//! of messages does not hold up the interface.

mod calls;
mod order;
mod phone;
mod render;
mod safe;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use ferrix_audio::Audio;
use ferrix_auth::Secret;
use ferrix_core::profiles;
use ferrix_core::vault::{self, VaultError};
use ferrix_core::{
    Bookmark, Browse, BufferId, BufferKind, BufferView, ChatMessage, ClientCertificate, Command, Engine,
    Fetched, Member, MessageKind, NetworkView, Phase, Profile, Purpose, Safe, Update, UploadView, Want, bots,
    input,
};
use ferrix_files::code;
use ferrix_irc::CaseMapping;
use ferrix_settings::Settings;
use ferrix_storage::{Hit, StorageError, Store};
use serde_json::{Value, json};
use tokio::sync::mpsc;
use zeroize::Zeroizing;

use self::order::Group;
use crate::files;
use crate::request::{Id, Request};
use crate::rows::{Row, Step, steps};
use crate::studio::{self, Studio};

/// The lists on the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum List {
    Networks,
    /// The conversations of the network that is shown.
    Conversations,
    Messages,
    Members,
    Hits,
    /// What is in the inbox: mentions or bookmarks.
    Marks,
}

/// Everything else on the screen, each as one JSON value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Part {
    /// Whether the database is open, and what is going on overall.
    Overview,
    /// The conversation that is open, and its network.
    Current,
    /// All conversations, for switching quickly.
    Everywhere,
    Settings,
    /// The commands of the bots in the open conversation.
    Bots,
    /// The files that are on their way.
    Uploads,
    /// The call of this person, and all others.
    Calls,
}

/// Where the interface is.
pub(crate) trait Screen {
    fn list(&mut self, list: List, steps: Vec<Step>);
    fn part(&mut self, part: Part, json: String);
    /// Something that happened once.
    fn event(&mut self, json: String);
    /// Where the pictures of calls go.
    fn pictures(&self) -> studio::Show;
    /// Asks the phone for something, see `system.rs`.
    fn system(&self, what: &str, with: &Value) -> Option<String>;
    /// What the camera of this device shows: width, height and pixels.
    fn camera(&self) -> Option<(u32, u32, Vec<u8>)>;
}

/// Where the files are.
#[derive(Debug, Clone)]
pub(crate) struct Paths {
    pub(crate) settings: PathBuf,
    pub(crate) data: PathBuf,
    /// For what the person takes along.
    pub(crate) downloads: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Stage {
    Starting,
    Locked {
        new: bool,
    },
    Ready,
    /// Ferrix cannot work; the text says why.
    Failed(String),
}

/// What makes a row of a message, to draw only changed ones again.
struct Drawn {
    message: Arc<ChatMessage>,
    around: render::Around,
    row: Row,
}

pub(crate) struct Presenter<S> {
    screen: S,
    paths: Paths,
    settings: Settings,
    /// The settings as they work.
    now: Settings,
    stage: Stage,
    engine: Option<Engine>,
    updates: Option<mpsc::UnboundedReceiver<Update>>,
    /// The database that the engine works with.
    safe: Option<Safe>,
    /// Whether the person has to type a passphrase to open it.
    protected: bool,
    /// What is written to a file right now.
    work: Option<std::thread::JoinHandle<()>>,
    /// A client certificate for a network that is not saved yet.
    certificate: Option<ClientCertificate>,
    /// The networks of a file, until the person has chosen.
    offered: Vec<profiles::Profile>,
    networks: Vec<NetworkView>,
    buffers: Vec<BufferView>,
    /// The network in the navigation.
    network: Option<i64>,
    /// The newest network before one was added, which is shown once it exists.
    adding: Option<i64>,
    /// The conversation on the screen.
    open: Option<BufferId>,
    /// What was open last in each network.
    last: BTreeMap<i64, String>,
    /// The parts of the list that the person opened or closed.
    turned: HashSet<(i64, String)>,
    messages: Vec<Arc<ChatMessage>>,
    complete: bool,
    members: Vec<Member>,
    /// Whether this person is an operator of the open channel.
    operator: bool,
    typing: Vec<String>,
    /// How many messages were unread when the conversation was opened, until
    /// it is known which one is the first.
    unread: usize,
    first_unread: Option<i64>,
    hits: Vec<Hit>,
    /// The profiles in the network of the open conversation.
    profiles: BTreeMap<String, Arc<Profile>>,
    mapping: CaseMapping,
    offers: Vec<bots::Offer>,
    workflows: Vec<bots::Workflow>,
    uploads: Vec<UploadView>,
    audio: Audio,
    sounds: Option<mpsc::UnboundedReceiver<ferrix_audio::Event>>,
    /// The sound that is fetched to be played, and from where on.
    sound: Option<(String, Duration)>,
    /// The video that is watched, and its file once it is there. The file is
    /// deleted with it.
    film: Option<(String, Option<tempfile::TempDir>)>,
    /// Where the voice message goes that is recorded.
    recording: Option<BufferId>,
    calls: calls::Calls,
    /// Opens with the database.
    studio: Option<Studio>,
    tell_studio: mpsc::UnboundedSender<studio::Event>,
    studio_events: Option<mpsc::UnboundedReceiver<studio::Event>>,
    /// Events for the interface from threads that were looking for something.
    found: mpsc::UnboundedSender<Value>,
    take_found: Option<mpsc::UnboundedReceiver<Value>>,
    phone: phone::Phone,
    drawn: HashMap<i64, Drawn>,
    lists: HashMap<List, Vec<Row>>,
    parts: HashMap<Part, String>,
}

/// Whether a version such as `1.10.0` comes after another one. One that is
/// still in the making, such as `1.10.0-beta`, comes before it is done.
fn is_newer(version: &str, than: &str) -> bool {
    let read = |text: &str| {
        let text = text.split('+').next().unwrap_or_default();
        let (numbers, rest) = text.split_once('-').map_or((text, None), |(a, b)| (a, Some(b)));
        let numbers: Vec<u64> = numbers.split('.').map(|number| number.parse().unwrap_or(0)).collect();
        (numbers, rest.is_none())
    };
    read(version) > read(than)
}

impl<S: Screen> Presenter<S> {
    pub(crate) fn new(screen: S, paths: Paths) -> Self {
        let (tell, sounds) = mpsc::unbounded_channel();
        let audio = Audio::start(move |event| {
            let _ = tell.send(event);
        });
        let (tell_studio, studio_events) = mpsc::unbounded_channel();
        let (found, take_found) = mpsc::unbounded_channel();
        Self {
            screen,
            paths,
            settings: Settings::default(),
            now: Settings::default(),
            stage: Stage::Starting,
            engine: None,
            updates: None,
            safe: None,
            protected: false,
            work: None,
            certificate: None,
            offered: Vec::new(),
            networks: Vec::new(),
            buffers: Vec::new(),
            network: None,
            adding: None,
            open: None,
            last: BTreeMap::new(),
            turned: HashSet::new(),
            messages: Vec::new(),
            complete: false,
            members: Vec::new(),
            operator: false,
            typing: Vec::new(),
            unread: 0,
            first_unread: None,
            hits: Vec::new(),
            profiles: BTreeMap::new(),
            mapping: CaseMapping::default(),
            offers: Vec::new(),
            workflows: Vec::new(),
            uploads: Vec::new(),
            audio,
            sounds: Some(sounds),
            sound: None,
            film: None,
            recording: None,
            calls: calls::Calls::default(),
            studio: None,
            tell_studio,
            studio_events: Some(studio_events),
            found,
            take_found: Some(take_found),
            phone: phone::Phone::default(),
            drawn: HashMap::new(),
            lists: HashMap::new(),
            parts: HashMap::new(),
        }
    }

    /// Runs until the interface is gone.
    pub(crate) async fn run(mut self, mut requests: mpsc::UnboundedReceiver<Request>) {
        self.start();
        let Some(mut sounds) = self.sounds.take() else { return };
        let Some(mut studio) = self.studio_events.take() else { return };
        let Some(mut found) = self.take_found.take() else { return };
        let tell = self.found.clone();
        // The system may take its time to answer.
        std::thread::spawn(move || {
            let _ = tell.send(json!({ "what": "motion", "reduced": crate::motion::is_reduced() }));
        });
        loop {
            tokio::select! {
                Some(event) = sounds.recv() => self.sound_event(event),
                Some(event) = studio.recv() => self.studio_event(event),
                Some(event) = found.recv() => {
                    let event = self.give(event);
                    self.screen.event(event.to_string());
                }
                request = requests.recv() => match request {
                    Some(request) => self.request(request),
                    None => return self.finish(),
                },
                update = next(&mut self.updates) => match update {
                    Some(update) => self.update(update),
                    None => self.updates = None,
                },
            }
        }
    }

    // --- start ---

    /// A file must not stay half written.
    fn finish(mut self) {
        self.finish_work();
    }

    fn start(&mut self) {
        let result = Settings::load(&self.paths.settings);
        match result {
            Ok(settings) => {
                self.now = settings.effective();
                self.settings = settings;
            }
            Err(error) => {
                return self.fail(&format!("{}\n\n{error}", self.paths.settings.display()));
            }
        }
        self.show_settings();
        self.open_vault();
    }

    fn fail(&mut self, text: &str) {
        self.stage = Stage::Failed(text.to_owned());
        self.show_settings();
        self.show_overview();
    }

    fn unlock(&mut self, passphrase: String) {
        if !matches!(self.stage, Stage::Locked { .. }) {
            return;
        }
        let why = match vault::open_with_passphrase(&self.paths.data, Zeroizing::new(passphrase)) {
            Ok(store) => {
                self.protected = true;
                return self.begin(store);
            }
            Err(VaultError::TooShort) => json!({ "what": "unlock-failed", "why": "short" }),
            Err(VaultError::Storage(StorageError::WrongKey)) => {
                json!({ "what": "unlock-failed", "why": "wrong" })
            }
            Err(error) => json!({ "what": "unlock-failed", "why": "other", "detail": error.to_string() }),
        };
        self.screen.event(why.to_string());
    }

    fn begin(&mut self, store: Store) {
        self.safe = Some(store.safe());
        match Engine::start(store, self.now.clone()) {
            Ok((mut engine, updates)) => {
                if let Some(media) = engine.take_media() {
                    let tell = self.tell_studio.clone();
                    self.studio = Some(Studio::start(media, self.screen.pictures(), tell));
                }
                #[cfg(not(any(target_os = "android", target_os = "ios")))]
                engine.send(Command::UseKey(ferrix_core::passkey::KeyHolder(Arc::new(ferrix_passkey::Keys))));
                self.engine = Some(engine);
                self.updates = Some(updates);
            }
            Err(error) => self.fail(&error.to_string()),
        }
    }

    // --- what the person wants ---

    fn send(&self, command: Command) {
        if let Some(engine) = &self.engine {
            engine.send(command);
        }
    }

    fn with_open(&self, command: impl FnOnce(BufferId) -> Command) {
        if let Some(open) = &self.open {
            self.send(command(open.clone()));
        }
    }

    fn request(&mut self, request: Request) {
        match request {
            Request::Unlock { passphrase } => self.unlock(passphrase.0),
            Request::Lock => self.lock(),
            Request::Chime => ferrix_audio::chime(self.settings.calls.speaker.clone()),
            Request::Protect { old, new } => self.protect(old, new),
            Request::BackUp { passphrase } => self.back_up(passphrase),
            Request::Restore { file, passphrase } => self.restore(&file, passphrase),
            Request::WriteMessages { form, id } => self.write_messages(form, id),
            Request::WriteNetworks => self.write_networks(),
            Request::ReadNetworks { file } => self.read_networks(&file),
            Request::TakeNetworks { which } => self.take_networks(&which),
            Request::ReadCertificate { file } => self.read_certificate(&file),
            Request::ProxyPassword { password } => {
                self.send(Command::ProxyPassword(Secret::new(password.0)));
            }
            Request::ForgetMessages { id } => self.send(Command::ForgetMessages(id.map(|id| id.0))),
            Request::Wipe => self.wipe(),
            Request::Pushed { network } => self.endpoint_changed(network),
            Request::Device { what, details } => {
                let answer = self.screen.system(&what, &details);
                let event = json!({ "what": "answered", "ask": what, "answer": answer });
                self.screen.event(event.to_string());
            }
            Request::PushAnew => self.push_anew(),
            Request::AddNetwork { config, password, channels, certificate } => {
                let certificate = self.certify(certificate);
                self.adding = Some(self.latest_network());
                self.send(Command::AddNetwork {
                    config,
                    password: Secret::new(password.0),
                    channels,
                    certificate,
                });
            }
            Request::EditNetwork { id, mut config, password, certificate } => {
                let certificate = self.certify(certificate);
                // What was confirmed for one server says nothing about another.
                let moved = self.networks.iter().find(|n| n.id == id).is_none_or(|network| {
                    (&network.config.host, network.config.port) != (&config.host, config.port)
                });
                if moved {
                    config.pin = None;
                }
                let password = password.map(|password| Secret::new(password.0));
                self.send(Command::UpdateNetwork { id, config, password, certificate });
            }
            Request::RemoveNetwork { id } => self.send(Command::RemoveNetwork(id)),
            Request::Connect { id } => self.send(Command::Connect(id)),
            Request::Disconnect { id } => self.send(Command::Disconnect(id)),
            Request::Trust { id, fingerprint } => {
                if let Ok(fingerprint) = fingerprint.parse() {
                    self.send(Command::AcceptCertificate { id, fingerprint });
                }
            }
            Request::ShowNetwork { id } => self.show_network(id),
            Request::Newest => self.send(Command::Newest),
            Request::Diagnose { id } => self.send(Command::Diagnose(id)),
            Request::Open { id } => {
                self.open_soon(id.0);
            }
            Request::Step { by, unread } => self.step(by, unread),
            Request::Close { id } => self.send(Command::Close(id.0)),
            Request::LoadOlder => self.with_open(Command::LoadOlder),
            Request::Send { id, text, reply } => {
                // The interface has checked it already.
                if let Ok(input) = input::parse(&text) {
                    self.first_unread = None;
                    self.send(Command::Input { buffer: id.0, input, reply_to: reply });
                } else if let Some(typed) = text.strip_prefix('/')
                    && let Ok(call) = bots::read_call(&self.offers, typed.trim())
                {
                    self.send(Command::CallBot { buffer: id.0, call });
                }
            }
            Request::Retry { message } => self.with_open(|buffer| Command::Retry { buffer, id: message }),
            Request::Discard { message } => self.with_open(|buffer| Command::Discard { buffer, id: message }),
            Request::React { msgid, emoji, on } => {
                self.with_open(|buffer| Command::React { buffer, msgid, emoji, on });
            }
            Request::Redact { msgid } => self.with_open(|buffer| Command::Redact { buffer, msgid }),
            Request::Typing { active } => self.with_open(|buffer| Command::Typing { buffer, active }),
            Request::Read => {
                self.seen();
                self.with_open(Command::MarkRead);
            }
            Request::Draft { id, text } => self.send(Command::Draft { buffer: id.0, text }),
            Request::Search { text } => self.send(Command::Search(text)),
            Request::Browse { what } => self.send(Command::Browse(what.into())),
            Request::Arrange { id, arrange } => self.send(Command::Arrange { buffer: id.0, arrange }),
            Request::Turn { group } => {
                if let Some(network) = self.network {
                    let group = (network, group);
                    if !self.turned.remove(&group) {
                        self.turned.insert(group);
                    }
                    self.show_conversations();
                }
            }
            Request::Bookmark { id, message, on, remind } => {
                let bookmark = on.then_some(Bookmark { remind });
                self.send(Command::Bookmark { buffer: id.0, id: message, bookmark });
            }
            Request::Channel { id, act } => self.send(Command::Channel { buffer: id.0, act }),
            Request::Ask { network, question } => self.send(Command::Ask { network, question }),
            Request::WantCommands => self.with_open(Command::WantCommands),
            Request::TellBot { workflow, action, step, text } => {
                if let Some(network) = self.open.as_ref().map(|open| open.network) {
                    self.send(Command::TellBot { network, workflow, action, step, text });
                }
            }
            Request::Attach { id, file } => {
                let source = match file {
                    Some(file) => files::from_address(&file),
                    None => files::from_clipboard(),
                };
                match source {
                    Some(source) => {
                        let purpose = Purpose::Message { buffer: id.0, voice: None };
                        self.send(Command::Upload { source, purpose });
                    }
                    None => self.screen.event(json!({ "what": "nothing-to-attach" }).to_string()),
                }
            }
            Request::Photo { id } => {
                if let Some(source) = self.screen.camera().and_then(files::photo) {
                    let purpose = Purpose::Message { buffer: id.0, voice: None };
                    self.send(Command::Upload { source, purpose });
                }
            }
            Request::Scan { file } => {
                let text = match file {
                    Some(file) => files::path(&file).and_then(|path| files::code(&path)),
                    None => self.screen.camera().and_then(|(w, h, data)| code::read_pixels(w, h, data)),
                };
                self.screen.event(json!({ "what": "scanned", "text": text }).to_string());
            }
            Request::Gallery { id } => self.send(Command::Gallery(id.0)),
            Request::Shelf { clear } => self.send(Command::Shelf { clear }),
            Request::Face { network, file } => {
                if let Some(source) = files::from_address(&file) {
                    self.send(Command::Upload { source, purpose: Purpose::Face { network } });
                }
            }
            Request::Play { network, link, at } => {
                self.sound = Some((link.clone(), Duration::from_millis(at)));
                self.send(Command::Fetch { network, link, want: Want::Content });
            }
            Request::StopSound => {
                self.sound = None;
                self.audio.stop();
            }
            Request::Watch { network, link } => {
                self.sound = None;
                self.audio.stop();
                self.film = Some((link.clone(), None));
                self.send(Command::Fetch { network, link, want: Want::Content });
            }
            Request::StopWatching => self.film = None,
            Request::Record { id } => {
                self.microphone_off();
                if !self.may_listen() {
                    return self.screen.event(json!({ "what": "recorded" }).to_string());
                }
                self.sound = None;
                self.recording = Some(id.0);
                self.audio.record();
            }
            Request::EndRecording { send: true } => self.audio.finish(),
            Request::EndRecording { send: false } => {
                self.recording = None;
                self.audio.discard();
            }
            Request::RetryUpload { id } => self.send(Command::RetryUpload(id)),
            Request::CancelUpload { id } => self.send(Command::CancelUpload(id)),
            Request::Fetch { network, link, want } => {
                let want = files::want(want);
                self.send(Command::Fetch { network, link, want });
            }
            Request::Enroll { config, step } => self.send(Command::Enroll { config, step }),
            Request::Call { network, call } => self.call(network, call),
            Request::Look { look } => self.look(look),
            Request::Devices => self.list_devices(),
            Request::Surfaces => self.list_surfaces(),
            Request::Settings { settings } => self.change_settings(*settings),
        }
    }

    fn change_settings(&mut self, settings: Settings) {
        // What the file would not accept when it is read must not get there.
        let checked = settings.to_toml().and_then(|text| Settings::parse(&text));
        match checked.and_then(|settings| settings.save(&self.paths.settings).map(|()| settings)) {
            Ok(settings) => {
                let before = std::mem::replace(&mut self.now, settings.effective());
                let redraw = before.interface != self.now.interface;
                self.settings = settings;
                self.send(Command::Settings(Box::new(self.now.clone())));
                if redraw {
                    self.show_messages();
                }
                self.set_scene();
                self.set_phone();
            }
            Err(error) => {
                let event = json!({ "what": "settings-failed", "detail": error.to_string() });
                self.screen.event(event.to_string());
                // The interface shows the change already.
                self.parts.remove(&Part::Settings);
            }
        }
        self.show_settings();
    }

    /// The conversation to show in a network: the last one, or a channel.
    fn preferred(&self, network: i64) -> Option<BufferId> {
        let of = || self.buffers.iter().filter(move |b| b.id.network == network);
        let last = self.last.get(&network);
        of().find(|b| Some(&b.id.key) == last)
            .or_else(|| {
                let groups = order::grouped(&self.buffers, Some(network));
                let shown =
                    groups.iter().filter(|(group, _)| !matches!(group, Group::Server | Group::Archive));
                shown.flat_map(|(_, members)| members).next().copied()
            })
            .or_else(|| of().next())
            .map(|b| b.id.clone())
    }

    fn show_network(&mut self, network: i64) {
        self.network = Some(network);
        if let Some(id) = self.preferred(network) {
            self.send(Command::Open(Some(id)));
        }
        self.show_conversations();
        self.show_networks();
    }

    fn step(&self, by: isize, unread: bool) {
        // In the order of the list.
        let of = |network: i64| {
            let groups = order::grouped(&self.buffers, Some(network));
            let shown =
                groups.into_iter().filter(|(group, _)| !matches!(group, Group::Server | Group::Archive));
            shown.flat_map(|(_, members)| members).collect::<Vec<_>>()
        };
        let places: Vec<&BufferView> = if unread {
            let all = self.networks.iter().flat_map(|network| of(network.id));
            all.filter(|b| b.unread > 0 && !b.muted || Some(&b.id) == self.open.as_ref()).collect()
        } else {
            self.network.map(of).unwrap_or_default()
        };
        let Ok(count) = isize::try_from(places.len()) else { return };
        if count == 0 {
            return;
        }
        let now = places.iter().position(|b| Some(&b.id) == self.open.as_ref());
        let now = now.and_then(|at| isize::try_from(at).ok());
        let next = now.map_or(if by > 0 { 0 } else { count - 1 }, |now| (now + by).rem_euclid(count));
        if let Some(buffer) = usize::try_from(next).ok().and_then(|next| places.get(next)) {
            self.send(Command::Open(Some(buffer.id.clone())));
        }
    }

    // --- what has changed ---

    fn update(&mut self, update: Update) {
        match update {
            Update::Networks(networks) => {
                self.networks = networks;
                self.stage = Stage::Ready;
                self.show_networks();
                self.show_everywhere();
                self.show_current();
                self.show_overview();
                self.show_calls();
                self.set_phone();
            }
            Update::Buffers(buffers) => {
                self.buffers = buffers;
                // The one that was asked for, and not the last one after it.
                if !self.open_wanted() {
                    self.choose();
                }
                self.show_networks();
                self.show_conversations();
                self.show_everywhere();
                self.show_current();
                self.show_overview();
                self.show_calls();
            }
            Update::Opened { buffer, draft } => {
                self.opened();
                self.unread = self.buffers.iter().find(|b| b.id == buffer).map_or(0, |b| b.unread);
                self.first_unread = None;
                self.last.insert(buffer.network, buffer.key.clone());
                self.network = Some(buffer.network);
                let event = json!({ "what": "opened", "id": Id::text(&buffer), "draft": draft });
                if self.open.as_ref().is_none_or(|open| open.network != buffer.network) {
                    self.profiles.clear();
                }
                self.open = Some(buffer);
                self.offers.clear();
                self.workflows.clear();
                self.show_bots();
                self.messages.clear();
                self.members.clear();
                self.operator = false;
                self.typing.clear();
                self.drawn.clear();
                self.show_networks();
                self.show_conversations();
                self.show_current();
                // Before its messages, so that the interface can get ready.
                self.screen.event(event.to_string());
            }
            Update::Messages { buffer, messages, complete } => {
                if self.open.as_ref() == Some(&buffer) {
                    self.messages = messages;
                    self.complete = complete;
                    self.show_messages();
                    self.show_current();
                }
            }
            Update::Members { buffer, members, operator } => {
                if self.open.as_ref() == Some(&buffer) {
                    self.members = members;
                    self.operator = operator;
                    self.show_members();
                    self.show_calls();
                    self.show_current();
                }
            }
            Update::Typing { buffer, nicks } => {
                if self.open.as_ref() == Some(&buffer) {
                    self.typing = nicks;
                    self.show_current();
                }
            }
            Update::Found { query, hits } => {
                self.hits = hits;
                let rows = self.hit_rows(&self.hits);
                self.show(List::Hits, rows);
                self.screen
                    .event(json!({ "what": "found", "query": query, "count": self.hits.len() }).to_string());
            }
            Update::Browsed { what, hits } => {
                let rows = self.hit_rows(&hits);
                self.show(List::Marks, rows);
                let what = match what {
                    Browse::Mentions => "mentions",
                    Browse::Bookmarks => "bookmarks",
                };
                self.screen
                    .event(json!({ "what": "browsed", "pane": what, "count": hits.len() }).to_string());
            }
            Update::Gallery { buffer, messages } => {
                let event = json!({
                    "what": "gallery",
                    "id": Id::text(&buffer),
                    "items": messages.iter().flat_map(files::items).collect::<Vec<_>>(),
                });
                self.screen.event(event.to_string());
            }
            Update::Shelf { bytes } => {
                self.screen.event(json!({ "what": "shelf", "bytes": bytes }).to_string());
            }
            Update::Woke { slept } => {
                self.screen.event(json!({ "what": "woke", "slept": slept }).to_string());
            }
            Update::Diagnosis { network, checks } => {
                let event = json!({ "what": "diagnosis", "network": network, "checks": checks });
                self.screen.event(event.to_string());
            }
            Update::Newest(newest) => {
                let mine = env!("CARGO_PKG_VERSION");
                let (version, why) = match newest {
                    Ok(version) => (version, None),
                    Err(why) => (None, Some(why)),
                };
                let newer = version.as_deref().is_some_and(|version| is_newer(version, mine));
                let event =
                    json!({ "what": "newest", "version": version, "newer": newer, "mine": mine, "why": why });
                self.screen.event(event.to_string());
            }
            Update::Reminder(hit) => {
                let mut value = render::hit(&hit, self.name_of(&hit), "");
                value["what"] = json!("reminder");
                self.screen.event(value.to_string());
            }
            Update::Profiles { network, mapping, profiles } => {
                if self.open.as_ref().is_some_and(|open| open.network == network) {
                    (self.mapping, self.profiles) = (mapping, profiles);
                    self.show_members();
                    self.show_messages();
                    self.show_conversations();
                    self.show_current();
                }
            }
            Update::Bots { buffer, offers, workflows } => {
                if self.open.as_ref() == Some(&buffer) {
                    self.offers = offers;
                    self.show_bots();
                    if self.workflows != workflows {
                        self.workflows = workflows;
                        self.show_messages();
                    }
                }
            }
            Update::Answer { network, answer } => {
                if let Some(event) = render::answer(network, &answer) {
                    self.screen.event(event.to_string());
                }
            }
            Update::Calls(views) => self.calls_changed(views),
            Update::Uploads(uploads) => {
                self.uploads = uploads;
                self.show_uploads();
            }
            Update::Fetched { link, want: Want::Content, result }
                if self.film.as_ref().is_some_and(|(film, _)| *film == link) =>
            {
                let (event, file) = files::film(&link, &result);
                self.film = Some((link, file));
                self.screen.event(event.to_string());
            }
            Update::Fetched { link, result: Ok(Fetched::Content(opened)), .. } => {
                // Unless something else was wanted in the meantime.
                if let Some((_, at)) = self.sound.take_if(|(wanted, _)| *wanted == link) {
                    self.audio.play(link, opened.content.as_slice().into(), at);
                }
            }
            Update::Fetched { link, want, result } => {
                let event = self.give(files::fetched(&link, &want, &result));
                self.screen.event(event.to_string());
            }
            Update::FaceReady { network, link } => {
                let event = json!({ "what": "face-ready", "network": network, "link": link });
                self.screen.event(event.to_string());
            }
            Update::Enrolled { host, result } => {
                self.screen.event(render::enrolled(&host, &result).to_string());
            }
            Update::Notice { network, notice } => {
                self.screen.event(render::notice(network, &notice).to_string());
            }
            Update::StorageFailed(error) => {
                if self.stage == Stage::Ready {
                    let event = json!({ "what": "storage-failed", "detail": error });
                    self.screen.event(event.to_string());
                } else {
                    self.fail(&error);
                }
            }
        }
    }

    fn sound_event(&mut self, event: ferrix_audio::Event) {
        if let ferrix_audio::Event::Recorded(recording) = event {
            self.screen.event(json!({ "what": "recorded" }).to_string());
            if let Some(buffer) = self.recording.take() {
                let source = files::voice(recording.data);
                let purpose = Purpose::Message { buffer, voice: Some(recording.tag) };
                self.send(Command::Upload { source, purpose });
            }
        } else {
            self.screen.event(files::sound(&event).to_string());
        }
    }

    fn name_of<'a>(&'a self, hit: &'a Hit) -> &'a str {
        let of = |b: &&BufferView| b.id.network == hit.network && b.id.key == hit.buffer;
        self.buffers.iter().find(of).map_or(hit.buffer.as_str(), |b| &b.name)
    }

    fn hit_rows(&self, hits: &[Hit]) -> Vec<Row> {
        let rows = hits.iter().map(|hit| {
            let network = self.networks.iter().find(|n| n.id == hit.network);
            let value = render::hit(hit, self.name_of(hit), network.map_or("", |n| &n.name));
            Row::new(hit.message.id.to_string(), &value)
        });
        rows.collect()
    }

    /// Networks that are added later have higher ids.
    fn latest_network(&self) -> i64 {
        self.buffers.iter().map(|b| b.id.network).max().unwrap_or(0)
    }

    /// Opens something else when there is nothing open any more, or something
    /// new.
    fn choose(&mut self) {
        let latest = self.latest_network();
        if self.adding.is_some_and(|before| latest > before) {
            self.adding = None;
            self.show_network(latest);
            return;
        }
        if self.open.as_ref().is_some_and(|id| self.buffers.iter().any(|b| b.id == *id)) {
            return;
        }
        let has_network = |id: &i64| self.buffers.iter().any(|b| b.id.network == *id);
        match self.network.filter(has_network).or_else(|| self.buffers.first().map(|b| b.id.network)) {
            Some(id) => self.show_network(id),
            None => {
                self.network = None;
                self.open = None;
                self.messages.clear();
                self.drawn.clear();
                self.show(List::Messages, Vec::new());
                self.show(List::Members, Vec::new());
            }
        }
    }

    // --- what is shown ---

    fn show(&mut self, list: List, rows: Vec<Row>) {
        let old = self.lists.entry(list).or_default();
        let steps = steps(old, &rows);
        if !steps.is_empty() {
            *old = rows;
            self.screen.list(list, steps);
        }
    }

    fn show_part(&mut self, part: Part, value: &Value) {
        let json = value.to_string();
        if self.parts.get(&part) != Some(&json) {
            self.parts.insert(part, json.clone());
            self.screen.part(part, json);
        }
    }

    fn show_settings(&mut self) {
        // What the person has chosen, and what that comes to.
        match serde_json::to_value((&self.settings, &self.now)) {
            Ok(value) => {
                let value = json!({ "chosen": value[0], "now": value[1] });
                self.show_part(Part::Settings, &value);
            }
            Err(error) => tracing::error!("settings: {error}"),
        }
    }

    fn show_overview(&mut self) {
        let (stage, detail) = match &self.stage {
            Stage::Starting => ("starting", ""),
            Stage::Locked { new: true } => ("new", ""),
            Stage::Locked { new: false } => ("locked", ""),
            Stage::Ready => ("ready", ""),
            Stage::Failed(text) => ("failed", text.as_str()),
        };
        let value = json!({
            "stage": stage,
            "detail": detail,
            "networks": self.networks.len(),
            "mentions": self.buffers.iter().filter(|b| !b.muted).map(|b| b.mentions).sum::<usize>(),
            "unread": self.buffers.iter().filter(|b| !b.muted).map(|b| b.unread).sum::<usize>(),
            "minPassphrase": vault::MIN_PASSPHRASE,
            "protected": self.protected,
        });
        self.show_part(Part::Overview, &value);
    }

    fn show_networks(&mut self) {
        let rows = self.networks.iter().map(|network| {
            let of = || self.buffers.iter().filter(|b| b.id.network == network.id && !b.muted);
            let mut value = render::network(network);
            value["current"] = json!(self.network == Some(network.id));
            value["unread"] = json!(of().map(|b| b.unread).sum::<usize>());
            value["mentions"] = json!(of().map(|b| b.mentions).sum::<usize>());
            Row::new(network.id.to_string(), &value)
        });
        let rows = rows.collect();
        self.show(List::Networks, rows);
    }

    fn show_conversations(&mut self) {
        let mut rows = Vec::new();
        for (group, members) in order::grouped(&self.buffers, self.network) {
            let turned = self.network.is_some_and(|n| self.turned.contains(&(n, group.key())));
            let closed = (group == Group::Archive) != turned;
            if group != Group::Server {
                rows.push(group.head(&members, closed));
            }
            for buffer in members {
                let current = self.open.as_ref() == Some(&buffer.id);
                if closed && !current {
                    continue;
                }
                let mut value = render::conversation(buffer);
                value["current"] = json!(current);
                // The profiles are those of the open conversation.
                if self.open.as_ref().is_some_and(|open| open.network == buffer.id.network)
                    && let Some(profile) = self.profiles.get(&buffer.id.key)
                {
                    value["profile"] = json!(profile);
                }
                rows.push(Row::new(Id::text(&buffer.id), &value));
            }
        }
        self.show(List::Conversations, rows);
    }

    fn show_members(&mut self) {
        let rows =
            render::members(&self.members, |nick| self.profiles.get(&self.mapping.fold(nick)).cloned());
        self.show(List::Members, rows);
    }

    fn show_bots(&mut self) {
        match serde_json::to_value(&self.offers) {
            Ok(value) => self.show_part(Part::Bots, &value),
            Err(error) => tracing::error!("bots: {error}"),
        }
    }

    fn show_uploads(&mut self) {
        let value = self.uploads.iter().filter_map(|upload| {
            let (conversation, face) = match &upload.purpose {
                Purpose::Message { buffer, .. } => (Id::text(buffer), false),
                Purpose::Face { network } => (network.to_string(), true),
            };
            let mut value = serde_json::to_value(upload).ok()?;
            value["conversation"] = json!(conversation);
            value["face"] = json!(face);
            Some(value)
        });
        let value = value.collect();
        self.show_part(Part::Uploads, &value);
    }

    fn show_everywhere(&mut self) {
        let all = self.buffers.iter().map(|buffer| {
            let mut value = render::conversation(buffer);
            let network = self.networks.iter().find(|n| n.id == buffer.id.network);
            value["network"] = json!(network.map_or("", |n| n.name.as_str()));
            value
        });
        let value = Value::Array(all.collect());
        self.show_part(Part::Everywhere, &value);
    }

    fn show_current(&mut self) {
        let network = self.networks.iter().find(|n| Some(n.id) == self.network);
        let buffer = self.buffers.iter().find(|b| Some(&b.id) == self.open.as_ref());
        let mut value = json!({
            "id": "", "name": "", "topic": "", "kind": "server", "joined": false,
            "network": network.map(render::network),
        });
        if let Some(buffer) = buffer {
            let has = |cap: &str| network.is_some_and(|n| n.caps.iter().any(|c| c == cap));
            let online = network.is_some_and(|n| n.phase == Phase::Online);
            let can_write = match buffer.kind {
                BufferKind::Channel => online && buffer.joined,
                BufferKind::Direct => online,
                BufferKind::Server => false,
            };
            value["id"] = json!(Id::text(&buffer.id));
            value["name"] = json!(buffer.name);
            value["color"] = json!(render::name_color(&buffer.name));
            value["topic"] = json!(ferrix_irc::format::to_rich(&buffer.topic));
            value["kind"] = json!(render::kind(buffer.kind));
            value["joined"] = json!(buffer.joined);
            value["complete"] = json!(self.complete);
            value["members"] = json!(self.members.len());
            value["typing"] = json!(self.typing);
            value["canWrite"] = json!(can_write);
            // What is written now is sent once there is a connection.
            value["canQueue"] = json!(!online && buffer.kind != BufferKind::Server);
            value["secrecy"] = json!(buffer.secrecy);
            value["canReact"] = json!(can_write && has("message-tags"));
            if let Some(profile) = self.profiles.get(&buffer.id.key) {
                value["profile"] = json!(profile);
            }
            if let Some(network) = network {
                value["network"]["profile"] = json!(self.profiles.get(&self.mapping.fold(&network.nick)));
                value["operator"] = json!(self.operator);
            }
            value["canRedact"] = json!(can_write && has("draft/message-redaction"));
        }
        self.show_part(Part::Current, &value);
    }

    fn show_messages(&mut self) {
        if self.unread > 0 && !self.messages.is_empty() {
            let others = |m: &&Arc<ChatMessage>| !m.own && !matches!(m.kind, MessageKind::Event(_));
            let first = self.messages.iter().rev().filter(others).take(self.unread).last();
            self.first_unread = first.map(|m| m.id);
            self.unread = 0;
        }
        let nick = self
            .networks
            .iter()
            .find(|n| self.open.as_ref().is_some_and(|open| open.network == n.id))
            .map_or("", |n| n.nick.as_str());
        let shown = self.messages.iter().filter(|m| {
            self.now.interface.show_join_part
                || !matches!(m.kind, MessageKind::Event(e) if render::is_minor(e))
        });
        let by_msgid: HashMap<&str, &Arc<ChatMessage>> =
            self.messages.iter().filter_map(|m| Some((m.msgid.as_deref()?, m))).collect();
        let mut rows = Vec::with_capacity(self.messages.len());
        let mut drawn = HashMap::with_capacity(self.messages.len());
        let mut previous: Option<&Arc<ChatMessage>> = None;
        for message in shown {
            let around = render::Around {
                previous: previous.map_or(0, |p| p.time),
                starts: previous.is_none_or(|p| render::starts_group(p, message)),
                reply: message.reply_to.as_deref().and_then(|id| by_msgid.get(id)).map(|m| Arc::clone(m)),
                first_unread: self.first_unread == Some(message.id),
                nick: nick.to_owned(),
                markdown: self.now.interface.markdown,
                previews: self.now.interface.link_previews,
                profile: self.profiles.get(&self.mapping.fold(&message.nick)).cloned(),
                work: self
                    .workflows
                    .iter()
                    .filter(|work| message.msgid.as_ref() == Some(&work.trigger))
                    .cloned()
                    .collect(),
            };
            previous = Some(message);
            let old = self
                .drawn
                .remove(&message.id)
                .filter(|old| Arc::ptr_eq(&old.message, message) && old.around.same(&around));
            let now = old.unwrap_or_else(|| Drawn {
                message: Arc::clone(message),
                row: render::message(message, &around),
                around,
            });
            rows.push(now.row.clone());
            drawn.insert(message.id, now);
        }
        self.drawn = drawn;
        self.show(List::Messages, rows);
    }
}

/// The next update; never, while there is no engine.
async fn next(updates: &mut Option<mpsc::UnboundedReceiver<Update>>) -> Option<Update> {
    match updates {
        Some(updates) => updates.recv().await,
        None => std::future::pending().await,
    }
}

#[cfg(test)]
mod tests;
