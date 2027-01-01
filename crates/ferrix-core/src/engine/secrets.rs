//! Encrypts and decrypts for one account on one network.
//!
//! All of it is done by one task, one thing after the other, so that messages
//! keep their order. It asks the server through the session, like everything
//! else that goes over the connection.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use ferrix_e2ee::{
    Bundle, Change, DATA_TAG, DeviceState, Directory, DirectoryError, Engine, Error, Letter, Listed, Locked,
    Mail, Opened, Sealed, Status, StoreError, UPLOAD_TAG,
};
use ferrix_irc::{CaseMapping, Message, time};
use ferrix_storage::Keys;
use tokio::sync::{mpsc, oneshot};

use crate::answer::{Answer, Outcome};
use crate::secrets::{KeyQuestion, KeyStatus, Reply, Request, Standing, Unsealed};

/// Characters of an upload in one line.
const PIECE: usize = 4000;
/// Bytes of names in one line.
const NAMES: usize = 380;
const ANSWER: Duration = Duration::from_secs(30);
/// The server counts the key requests of the last minute.
const LIMITED_WAIT: Duration = Duration::from_secs(5);
const LIMITED_TRIES: usize = 14;
/// Published keys are replaced now and then, also while one stays connected.
const TEND: Duration = Duration::from_secs(3600);
/// Keys of older messages are not asked for again.
const FRESH: i64 = 10 * 60_000;

/// What a worker tells the engine.
pub(super) struct Event {
    pub(super) network: i64,
    /// Tells this worker from one that there was before.
    pub(super) worker: u64,
    pub(super) what: What,
}

pub(super) enum What {
    Reply(Reply),
    /// Ask the server: the last of these lines is the one it answers.
    Keys(Vec<Message>, oneshot::Sender<Vec<Message>>),
}

/// The devices of others, as long as the server reports changes.
#[derive(Debug, Default)]
struct Lists {
    known: HashMap<String, Vec<Listed>>,
    /// Grows with each change: an answer from before it is out of date.
    version: u64,
}

fn locked(lists: &Mutex<Lists>) -> MutexGuard<'_, Lists> {
    lists.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The way to a running worker. It ends when this is dropped.
#[derive(Debug)]
pub(super) struct Worker {
    pub(super) number: u64,
    pub(super) account: String,
    requests: mpsc::UnboundedSender<Request>,
    lists: Arc<Mutex<Lists>>,
}

impl Worker {
    /// `keep` is how many days messages are kept, or 0.
    pub(super) fn start(
        (network, number): (i64, u64),
        account: String,
        mapping: CaseMapping,
        keys: Keys,
        keep: u32,
        events: mpsc::UnboundedSender<Event>,
    ) -> Self {
        let (requests, to_do) = mpsc::unbounded_channel();
        let lists = Arc::new(Mutex::new(Lists::default()));
        let way = Way { network, worker: number, events };
        let server = Server { way: way.clone(), lists: Arc::clone(&lists), mapping };
        let engine = Engine::new(account.clone(), "ferrix", KeyStore(keys), server, time::now);
        let desk = Desk { engine, way, account: account.clone(), fetched: HashSet::new(), started: false };
        tokio::spawn(desk.run(to_do, keep));
        Self { number, account, requests, lists }
    }

    pub(super) fn send(&self, request: Request) {
        if let Request::Changed { account } = &request {
            let mut lists = locked(&self.lists);
            lists.known.remove(account);
            lists.version += 1;
        }
        let _ = self.requests.send(request);
    }

    /// The connection is gone: changes are not reported any more.
    pub(super) fn disconnected(&self) {
        let mut lists = locked(&self.lists);
        lists.known.clear();
        lists.version += 1;
    }
}

struct KeyStore(Keys);

fn store_error(error: ferrix_storage::StorageError) -> StoreError {
    StoreError(error.to_string())
}

impl ferrix_e2ee::Store for KeyStore {
    fn get(&self, key: &str) -> Result<Option<Vec<u8>>, StoreError> {
        self.0.get(key).map_err(store_error)
    }

    fn list(&self, prefix: &str) -> Result<Vec<(String, Vec<u8>)>, StoreError> {
        self.0.list(prefix).map_err(store_error)
    }

    fn write(&mut self, changes: Vec<Change>) -> Result<(), StoreError> {
        self.0.write(changes).map_err(store_error)
    }
}

// --- the key directory of the server ---

#[derive(Clone)]
struct Way {
    network: i64,
    worker: u64,
    events: mpsc::UnboundedSender<Event>,
}

impl Way {
    fn send(&self, what: What) {
        let _ = self.events.send(Event { network: self.network, worker: self.worker, what });
    }

    fn reply(&self, reply: Reply) {
        self.send(What::Reply(reply));
    }
}

struct Server {
    way: Way,
    lists: Arc<Mutex<Lists>>,
    mapping: CaseMapping,
}

fn refused(code: &str, text: &str) -> DirectoryError {
    DirectoryError { code: code.to_owned(), text: text.to_owned() }
}

fn keys<'a>(params: impl IntoIterator<Item = &'a str>) -> Message {
    Message::new("KEYS", params)
}

/// `names` in groups that fit into a line, of at most `count`.
fn in_lines(names: &[String], count: usize) -> Vec<Vec<&str>> {
    let mut lines: Vec<Vec<&str>> = Vec::new();
    let mut size = 0;
    for name in names {
        size += name.len() + 1;
        match lines.last_mut() {
            Some(line) if size <= NAMES && line.len() < count => line.push(name),
            _ => {
                lines.push(vec![name]);
                size = name.len() + 1;
            }
        }
    }
    lines
}

impl Server {
    /// Asks, and again after a while when the server says it is too much.
    async fn ask(&self, lines: Vec<Message>) -> Result<Vec<Message>, DirectoryError> {
        for attempt in 1.. {
            let (reply, answer) = oneshot::channel();
            self.way.send(What::Keys(lines.clone(), reply));
            let answer = match tokio::time::timeout(ANSWER, answer).await {
                Ok(Ok(answer)) => answer,
                Ok(Err(_)) => return Err(refused("CLOSED", "the connection closed")),
                Err(_) => return Err(refused("TIMEOUT", "the server did not answer")),
            };
            let Some(fail) = answer.iter().find(|m| m.command == "FAIL") else { return Ok(answer) };
            if fail.param(1) != "RATE_LIMITED" || attempt >= LIMITED_TRIES {
                return Err(refused(fail.param(1), fail.last()));
            }
            tokio::time::sleep(LIMITED_WAIT).await;
        }
        Err(refused("TIMEOUT", "the server did not answer"))
    }

    /// Uploads `data`; `then` says what it is for.
    async fn upload(&self, data: &str, then: Vec<Message>) -> Result<(), DirectoryError> {
        // The first one forgets what an upload that failed left behind.
        let mut lines = vec![keys(["DATA"])];
        for piece in data.as_bytes().chunks(PIECE) {
            let piece = String::from_utf8_lossy(piece);
            lines.push(keys(["DATA"]).with_tag(UPLOAD_TAG, piece));
        }
        lines.extend(then);
        self.ask(lines).await.map(|_| ())
    }

    async fn put(&self, verb: &str, device: &str, value: &[u8]) -> Result<(), DirectoryError> {
        self.upload(&URL_SAFE_NO_PAD.encode(value), vec![keys([verb, device, "@"])]).await
    }
}

impl Directory for Server {
    async fn devices(&self, accounts: &[String]) -> Result<HashMap<String, Vec<Listed>>, DirectoryError> {
        let (mut found, version) = {
            let lists = locked(&self.lists);
            let known = |a: &String| lists.known.get(a).map(|list| (a.clone(), list.clone()));
            (accounts.iter().filter_map(known).collect::<HashMap<_, _>>(), lists.version)
        };
        let missing: Vec<String> = accounts.iter().filter(|a| !found.contains_key(*a)).cloned().collect();
        // Fourteen names fit into the parameters of a line.
        for some in in_lines(&missing, 14) {
            let mut new: HashMap<String, Vec<Listed>> = HashMap::new();
            for message in self.ask(vec![keys(std::iter::once("DEVICES").chain(some))]).await? {
                let account = self.mapping.fold(message.param(1));
                match message.param(0) {
                    "DEVICE" => new.entry(account).or_default().push(Listed {
                        device: message.param(2).to_owned(),
                        key: message.param(3).to_owned(),
                    }),
                    "ENDDEVICES" => {
                        new.entry(account).or_default();
                    }
                    _ => {}
                }
            }
            let mut lists = locked(&self.lists);
            if lists.version == version {
                lists.known.extend(new.clone());
            }
            found.extend(new);
        }
        Ok(found)
    }

    async fn fetch(&self, account: &str, device: &str) -> Result<Option<Bundle>, DirectoryError> {
        let answer = match self.ask(vec![keys(["FETCH", account, device])]).await {
            Ok(answer) => answer,
            Err(error) if error.code == "NO_SUCH_DEVICE" => return Ok(None),
            Err(error) => return Err(error),
        };
        let bundles: Vec<&Message> = answer.iter().filter(|m| m.param(0) == "BUNDLE").collect();
        let pieces: String = bundles.iter().filter_map(|m| m.tag(DATA_TAG)).collect();
        let json = if pieces.is_empty() {
            bundles.first().map(|m| m.last().as_bytes().to_vec()).unwrap_or_default()
        } else {
            URL_SAFE_NO_PAD.decode(pieces.trim_end_matches('=')).unwrap_or_default()
        };
        serde_json::from_slice(&json).map(Some).map_err(|_| refused("INVALID", "the keys cannot be read"))
    }

    async fn publish(&self, device: &str, bundle: &Bundle) -> Result<(), DirectoryError> {
        self.put("PUBLISH", device, &serde_json::to_vec(bundle).unwrap_or_default()).await
    }

    async fn add_prekeys(&self, device: &str, keys: &[String]) -> Result<(), DirectoryError> {
        self.put("PREKEYS", device, keys.join(" ").as_bytes()).await
    }

    async fn remove(&self, device: &str) -> Result<(), DirectoryError> {
        match self.ask(vec![keys(["REMOVE", device])]).await {
            Err(error) if error.code != "NO_SUCH_DEVICE" => Err(error),
            _ => Ok(()),
        }
    }

    async fn send(&self, to: &[String], letter: &str) -> Result<(), DirectoryError> {
        let names = in_lines(to, usize::MAX);
        let mut lines: Vec<Message> =
            names.into_iter().map(|some| keys(["TO", some.join(" ").as_str()])).collect();
        lines.push(keys(["SEND"]));
        self.upload(letter, lines).await
    }

    async fn mail(&self, device: &str) -> Result<Mail, DirectoryError> {
        let mut mail = Mail::default();
        let mut current: Option<Letter> = None;
        for message in self.ask(vec![keys(["MAIL", device])]).await? {
            match message.param(0) {
                "LETTER" => {
                    let id = message.param(2);
                    let mut letter =
                        current.take().filter(|letter| letter.id == id).unwrap_or_else(|| Letter {
                            id: id.to_owned(),
                            sender: self.mapping.fold(message.param(3)),
                            data: String::new(),
                        });
                    letter.data.push_str(message.tag(DATA_TAG).unwrap_or_default());
                    // `n/m`: the last piece has both the same.
                    if message.param(4).split_once('/').is_none_or(|(n, all)| n == all) {
                        mail.letters.push(letter);
                    } else {
                        current = Some(letter);
                    }
                }
                "ENDMAIL" => {
                    mail.more = message.param(2) == "+";
                    mail.prekeys = message.param(3).parse().unwrap_or(0);
                }
                _ => {}
            }
        }
        Ok(mail)
    }

    async fn acknowledge(&self, device: &str, ids: &[String]) -> Result<(), DirectoryError> {
        let acks: Vec<Message> =
            in_lines(ids, 12).into_iter().map(|some| keys(["ACK", device].into_iter().chain(some))).collect();
        for ack in acks {
            self.ask(vec![ack]).await?;
        }
        Ok(())
    }
}

// --- the work ---

struct Desk {
    engine: Engine<KeyStore, Server>,
    way: Way,
    account: String,
    /// Groups whose keys the mailbox did not have.
    fetched: HashSet<String>,
    started: bool,
}

const fn status(status: Status) -> KeyStatus {
    match status {
        Status::Starting => KeyStatus::Starting,
        Status::Ready => KeyStatus::Ready,
        Status::Pending => KeyStatus::Pending,
        Status::Removed => KeyStatus::Removed,
    }
}

impl From<Error> for Unsealed {
    fn from(error: Error) -> Self {
        let (code, who) = match error {
            Error::NotReady => ("starting", String::new()),
            Error::Changed(who) => ("changed", who),
            Error::Nobody(who) => ("nobody", who),
            Error::TooMany => ("too-many", String::new()),
            Error::Directory(error) if error.code == "CLOSED" => ("offline", String::new()),
            error => {
                tracing::warn!("a message could not be encrypted: {error}");
                ("error", String::new())
            }
        };
        Self { code, who }
    }
}

impl Desk {
    async fn run(mut self, mut to_do: mpsc::UnboundedReceiver<Request>, keep: u32) {
        if keep > 0
            && let Err(error) = self.engine.forget_before(time::now() - i64::from(keep) * 86_400_000)
        {
            tracing::warn!("old messages could not be forgotten: {error}");
        }
        let mut tend = tokio::time::interval(TEND);
        tend.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                request = to_do.recv() => match request {
                    Some(request) => self.handle(request).await,
                    None => return,
                },
                _ = tend.tick(), if self.started => {
                    // Without a connection, the next start does it.
                    let _ = self.engine.tend().await;
                    self.report(false).await;
                }
            }
        }
    }

    async fn handle(&mut self, request: Request) {
        match request {
            Request::Start { .. } => {
                self.started = true;
                self.start().await;
            }
            Request::Seal { id, content, accounts, strict } => {
                let value = self.engine.seal(*content, &accounts, strict).await.map_err(Unsealed::from);
                self.way.reply(Reply::Sealed { id, value });
            }
            Request::Open { id, sealed, live } => {
                let opened = self.open(&sealed, live).await;
                self.way.reply(Reply::Opened { id, opened });
            }
            Request::Forget { msgid } => {
                if let Err(error) = self.engine.forget(&msgid) {
                    tracing::warn!("a deleted message is still here: {error}");
                }
            }
            Request::Encrypts { place, on } => {
                if let Err(error) = self.engine.set_encrypts(&place, on).await {
                    tracing::info!("the other devices do not know of it yet: {error}");
                }
            }
            Request::Changed { account } => {
                self.engine.published(&account);
                if account == self.account {
                    self.start().await;
                } else {
                    self.way.reply(Reply::Answer(Answer::KeysChanged));
                }
            }
            Request::Receive => {
                let _ = self.engine.receive().await;
            }
            Request::HasKeys { account } => {
                let devices = match self.engine.status() {
                    Status::Starting => None,
                    _ => self.engine.has_devices(&account).await.ok(),
                };
                self.way.reply(Reply::HasKeys { account, yes: devices });
            }
            Request::Ask(question) => self.answer(question).await,
        }
        self.report(false).await;
    }

    async fn start(&mut self) {
        match self.engine.start().await {
            Ok(()) => self.report(true).await,
            // The next connection starts it again.
            Err(Error::Directory(error)) if error.code == "CLOSED" => {}
            Err(error) => {
                tracing::warn!("messages cannot be encrypted: {error}");
                let problem = error.to_string();
                self.way.reply(Reply::Standing(Standing {
                    status: KeyStatus::Failed,
                    problem,
                    ..Standing::default()
                }));
            }
        }
    }

    /// Passes on what has changed.
    async fn report(&mut self, always: bool) {
        let news = self.engine.take_news();
        if news.changed || always {
            let status = status(self.engine.status());
            let waiting = match status {
                KeyStatus::Ready => self.engine.own_devices().await.map_or(0, |devices| {
                    devices.iter().filter(|device| device.state == DeviceState::Pending).count()
                }),
                _ => 0,
            };
            self.way.reply(Reply::Standing(Standing {
                status,
                code: self.engine.code().ok().flatten(),
                waiting,
                problem: String::new(),
                device: self.engine.device(),
                places: self.engine.places().unwrap_or_default(),
            }));
            self.way.reply(Reply::Answer(Answer::KeysChanged));
        }
        if !news.joined.is_empty() || always {
            self.way.reply(Reply::Joined);
        }
    }

    async fn open(&mut self, sealed: &Sealed, live: bool) -> Opened {
        let mut opened = self.read(sealed);
        let Opened::Locked { why: Locked::Unknown, group: Some(group) } = &opened else { return opened };
        if !live {
            return opened;
        }
        let group = group.clone();
        // The handshake goes out before the message: it is in the mailbox.
        if self.fetched.insert(group.clone()) {
            let _ = self.engine.receive().await;
            opened = self.read(sealed);
        }
        if let (Opened::Locked { why: Locked::Unknown, .. }, Some(account)) = (&opened, &sealed.account)
            && time::now() - sealed.time < FRESH
        {
            let _ = self.engine.ask_again(account, &group).await;
        }
        opened
    }

    fn read(&mut self, sealed: &Sealed) -> Opened {
        self.engine.open(sealed).unwrap_or_else(|error| {
            // It stays, to be read later.
            tracing::warn!("an encrypted message could not be read: {error}");
            Opened::Locked { why: Locked::Unknown, group: None }
        })
    }

    async fn answer(&mut self, question: KeyQuestion) {
        let (what, result) = match question {
            KeyQuestion::Readers { conversation, accounts, without } => {
                let readers = self.engine.readers(&accounts).await;
                let complete = readers.is_ok();
                let readers = readers.unwrap_or_default();
                self.way.reply(Reply::Answer(Answer::Readers { conversation, readers, without, complete }));
                return;
            }
            KeyQuestion::Safety { account } => {
                let safety = self.engine.safety(&account).await;
                let known = safety.is_ok();
                let safety = safety.ok().flatten();
                self.way.reply(Reply::Answer(Answer::Safety { account, safety, known }));
                return;
            }
            KeyQuestion::Devices => {
                let devices = self.engine.own_devices().await.unwrap_or_default();
                self.way.reply(Reply::Answer(Answer::KeyDevices { devices }));
                return;
            }
            KeyQuestion::Trust { account, public, verified } => {
                ("key-trust", self.engine.trust(&account, &public, verified).await.map(|()| "done"))
            }
            KeyQuestion::Approve { device, code } => {
                let right = self.engine.approve(&device, &code).await;
                ("key-approve", right.map(|right| if right { "done" } else { "wrong-code" }))
            }
            KeyQuestion::Rename { device, name } => {
                ("key-rename", self.engine.rename(&device, &name).await.map(|()| "done"))
            }
            KeyQuestion::Remove { device } => {
                ("key-remove", self.engine.remove_device(&device).await.map(|()| "done"))
            }
            KeyQuestion::Reset => ("key-reset", self.engine.reset().await.map(|()| "done")),
            KeyQuestion::Rejoin => ("key-rejoin", self.engine.rejoin().await.map(|()| "done")),
        };
        let outcome = match result {
            Ok(code) => Outcome::Done { code: code.to_owned() },
            Err(error) => {
                let code = Unsealed::from(error).code;
                Outcome::Refused { code: code.to_owned(), text: String::new() }
            }
        };
        self.way.reply(Reply::Answer(Answer::Done { what, outcome }));
    }
}
