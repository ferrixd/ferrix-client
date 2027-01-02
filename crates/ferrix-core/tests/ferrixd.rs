//! The engine against a real ferrixd.
//!
//! `FERRIXD_BIN` names the server to test with:
//!
//! ```sh
//! cargo xtask test --suite ferrixd
//! ```

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

#[path = "ferrixd/access.rs"]
mod access;
#[path = "ferrixd/calls.rs"]
mod calls;
#[path = "ferrixd/passkeys.rs"]
mod passkeys;
#[path = "ferrixd/staff.rs"]
mod staff;

use std::collections::BTreeMap;
use std::io::{BufRead as _, Read as _, Write as _};
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::{Child, Command as Process, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ferrix_auth::{Method, Secret};
use ferrix_core::{
    Act, Answer, Arrange, Bookmark, Browse, BufferId, BufferView, Certify, ChatMessage, Command, Delivery,
    DeviceState, Engine, Enroll, Enrolled, EventKind, Fetched, FileProblem, KeyQuestion, KeyStatus, Member,
    MessageKind, ModeChange, NetworkConfig, NetworkView, Notice, Outcome, OwnDevice, Phase, Problem, Profile,
    Purpose, Question, Seal, Source, Update, UploadView, Want, bots, input,
};
use ferrix_settings::Settings;
use ferrix_storage::{Hit, Store};
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::sync::mpsc::error::TryRecvError;

/// Lets [`Server::write`] send many messages at once.
const FAST: &str = "[limits]\nrecv_burst = 1000\nrecv_rate = 1000\nrecv_queue = 1000";

const PATIENCE: Duration = Duration::from_secs(20);

struct Server {
    process: Child,
    dir: tempfile::TempDir,
    binary: PathBuf,
    tls: u16,
    plain: u16,
}

/// A port that no other test of this run has been given: the system may hand
/// out the same one again before its server listens.
fn free_port() -> u16 {
    static GIVEN: Mutex<Vec<u16>> = Mutex::new(Vec::new());
    let mut given = GIVEN.lock().unwrap();
    loop {
        let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        if !given.contains(&port) {
            given.push(port);
            return port;
        }
    }
}

impl Server {
    /// A server with the accounts alice and bob (password "correct horse"),
    /// and carol, who can only use PLAIN.
    fn start(extra: &str) -> Self {
        let binary = PathBuf::from(std::env::var_os("FERRIXD_BIN").expect("FERRIXD_BIN names the server"));
        let dir = tempfile::tempdir().unwrap();
        let (tls, plain) = (free_port(), free_port());
        let (cert, key) = (dir.path().join("cert.pem"), dir.path().join("key.pem"));
        let made = rcgen::generate_simple_self_signed(["localhost".to_owned()]).unwrap();
        std::fs::write(&cert, made.cert.pem()).unwrap();
        std::fs::write(&key, made.signing_key.serialize_pem()).unwrap();
        let config = format!(
            r#"
            [server]
            name = "irc.test.local"
            network = "FerrixTest"
            tls_bind = "127.0.0.1:{tls}"
            plain_bind = "127.0.0.1:{plain}"
            sts = {{ port = {tls}, duration = 3600 }}
            motd = ["Welcome to the test."]
            [tls]
            cert = {cert:?}
            key = {key:?}
            [persistence]
            path = {db:?}
            [multiclient]
            enabled = true
            [updates]
            enabled = false
            {extra}
            [[accounts]]
            name = "alice"
            password = "correct horse"
            [[accounts]]
            name = "bob"
            password = "correct horse"
            [[accounts]]
            name = "carol"
            password_hash = "{hash}"
            "#,
            db = dir.path().join("history.db"),
            hash = hash(&binary),
        );
        std::fs::write(dir.path().join("ferrixd.toml"), config).unwrap();
        let process = Self::spawn(&binary, &dir);
        let server = Self { process, dir, binary, tls, plain };
        server.wait();
        server
    }

    fn spawn(binary: &PathBuf, dir: &tempfile::TempDir) -> Child {
        let log = std::fs::File::create(dir.path().join("log")).unwrap();
        Process::new(binary)
            .args(["-c", "ferrixd.toml"])
            .current_dir(dir.path())
            .env("FERRIX_TEST_SFU", "a secret that is long enough for it")
            .stdout(log.try_clone().unwrap())
            .stderr(log)
            .spawn()
            .unwrap()
    }

    fn wait(&self) {
        let start = Instant::now();
        while std::net::TcpStream::connect(("127.0.0.1", self.tls)).is_err() {
            let log = || std::fs::read_to_string(self.dir.path().join("log")).unwrap_or_default();
            assert!(start.elapsed() < Duration::from_secs(5), "ferrixd does not start:\n{}", log());
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Writes messages as a guest, faster than a client would.
    fn write(&self, channel: &str, texts: impl Iterator<Item = String>) {
        let mut stream = std::net::TcpStream::connect(("127.0.0.1", self.plain)).unwrap();
        let mut lines = format!("NICK writer\r\nUSER w 0 * :w\r\nJOIN {channel}\r\n");
        for text in texts {
            lines += &format!("PRIVMSG {channel} :{text}\r\n");
        }
        stream.write_all((lines + "QUIT\r\n").as_bytes()).unwrap();
        // Until the server has taken everything and says goodbye.
        stream.set_read_timeout(Some(PATIENCE)).unwrap();
        std::io::copy(&mut stream, &mut std::io::sink()).unwrap();
    }

    fn stop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }

    fn start_again(&mut self) {
        self.process = Self::spawn(&self.binary, &self.dir);
        self.wait();
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop();
    }
}

fn hash(binary: &PathBuf) -> String {
    let mut process = Process::new(binary)
        .arg("hash-password")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    process.stdin.take().unwrap().write_all(b"correct horse\n").unwrap();
    String::from_utf8(process.wait_with_output().unwrap().stdout).unwrap().trim().to_owned()
}

/// A person with a client.
struct Client {
    engine: Engine,
    updates: UnboundedReceiver<Update>,
    networks: Vec<NetworkView>,
    buffers: Vec<BufferView>,
    messages: Vec<Arc<ChatMessage>>,
    members: Vec<Member>,
    typing: Vec<String>,
    hits: Vec<Hit>,
    reminders: Vec<Hit>,
    notices: Vec<Notice>,
    answers: Vec<Answer>,
    profiles: BTreeMap<String, Arc<Profile>>,
    offers: Vec<bots::Offer>,
    workflows: Vec<bots::Workflow>,
    enrolled: Vec<Enrolled>,
    uploads: Vec<UploadView>,
    fetched: Vec<Result<Fetched, FileProblem>>,
    face: Option<String>,
    calls: ferrix_core::calls::View,
    checks: Vec<ferrix_network::Check>,
    shelf: i64,
}

impl Client {
    fn new(settings: Settings) -> Self {
        Self::with(Store::in_memory().unwrap(), settings)
    }

    fn with(store: Store, settings: Settings) -> Self {
        let (engine, updates) = Engine::start(store, settings).unwrap();
        Self {
            engine,
            updates,
            networks: vec![],
            buffers: vec![],
            messages: vec![],
            members: vec![],
            typing: vec![],
            hits: vec![],
            reminders: vec![],
            notices: vec![],
            answers: vec![],
            profiles: BTreeMap::new(),
            offers: vec![],
            workflows: vec![],
            enrolled: vec![],
            uploads: vec![],
            fetched: vec![],
            face: None,
            calls: Default::default(),
            checks: vec![],
            shelf: 0,
        }
    }

    /// A client that is online, after confirming the certificate.
    fn online(server: &Server, nick: &str, channels: &[&str]) -> Self {
        let mut client = Self::new(Settings::default());
        client.add(server, nick, channels);
        client.confirm_certificate();
        client.until("online", |c| c.phase() == Phase::Online);
        for channel in channels {
            client.until("joined", |c| c.buffers.iter().any(|b| b.name == *channel && b.joined));
        }
        client
    }

    fn add(&mut self, server: &Server, nick: &str, channels: &[&str]) {
        let config = NetworkConfig {
            host: "localhost".into(),
            port: server.tls,
            nick: nick.into(),
            account: nick.trim_end_matches(char::is_numeric).into(),
            ..NetworkConfig::default()
        };
        self.add_config(config, "correct horse", channels);
    }

    fn add_config(&mut self, config: NetworkConfig, password: &str, channels: &[&str]) {
        let channels = channels.iter().map(|c| (*c).to_owned()).collect();
        self.engine.send(Command::AddNetwork {
            config,
            password: Secret::new(password),
            channels,
            certificate: Certify::Keep,
        });
    }

    fn confirm_certificate(&mut self) {
        self.until("the certificate", |c| matches!(c.problem(), Some(Problem::Certificate { .. })));
        let Some(Problem::Certificate { fingerprint: Some(fingerprint), .. }) = self.problem() else {
            panic!("no fingerprint")
        };
        self.engine.send(Command::AcceptCertificate { id: self.networks[0].id, fingerprint });
    }

    /// Ends the connection and makes a new one. In two steps, because a new one
    /// can be there before anybody has seen that the old one is gone.
    fn reconnect(&mut self) {
        let id = self.networks[0].id;
        self.engine.send(Command::Disconnect(id));
        self.until("gone", |c| c.phase() == Phase::Offline);
        self.engine.send(Command::Connect(id));
    }

    fn phase(&self) -> Phase {
        self.networks.first().map_or(Phase::Offline, |n| n.phase)
    }

    fn problem(&self) -> Option<Problem> {
        self.networks.first()?.problem.clone()
    }

    fn id(&self, key: &str) -> BufferId {
        BufferId { network: self.networks[0].id, key: key.into() }
    }

    fn buffer(&self, key: &str) -> Option<&BufferView> {
        self.buffers.iter().find(|b| b.id.key == key)
    }

    fn open(&mut self, key: &str) {
        self.engine.send(Command::Open(Some(self.id(key))));
    }

    fn write(&self, key: &str, text: &str) {
        let input = input::parse(text).unwrap();
        self.engine.send(Command::Input { buffer: self.id(key), input, reply_to: None });
    }

    fn act(&self, key: &str, act: Act) {
        self.engine.send(Command::Channel { buffer: self.id(key), act });
    }

    /// Asks, and waits for an answer that fits.
    #[track_caller]
    fn ask(&mut self, question: Question, fits: impl Fn(&Answer) -> bool) -> Answer {
        self.answers.clear();
        self.engine.send(Command::Ask { network: self.networks[0].id, question });
        self.until("an answer", |c| c.answers.iter().any(&fits));
        self.answers.iter().find(|a| fits(a)).unwrap().clone()
    }

    fn find(&self, text: &str) -> Option<&Arc<ChatMessage>> {
        self.messages.iter().find(|m| m.text == text)
    }

    fn texts(&self) -> Vec<&str> {
        let chat = self.messages.iter().filter(|m| !matches!(m.kind, MessageKind::Event(_)));
        chat.map(|m| m.text.as_str()).collect()
    }

    #[track_caller]
    fn until(&mut self, what: &str, done: impl Fn(&Self) -> bool) {
        let start = Instant::now();
        loop {
            match self.updates.try_recv() {
                Ok(update) => self.apply(update),
                Err(TryRecvError::Disconnected) => panic!("the engine ended before {what}"),
                Err(TryRecvError::Empty) if done(self) => return,
                Err(TryRecvError::Empty) => std::thread::sleep(Duration::from_millis(3)),
            }
            assert!(
                start.elapsed() < PATIENCE,
                "waited too long for {what}\n{:#?}\n{:?}\n{:?}\n{:?}\n{:?}",
                self.networks,
                self.calls,
                self.answers,
                self.texts(),
                self.notices
            );
        }
    }

    fn apply(&mut self, update: Update) {
        match update {
            Update::Networks(networks) => self.networks = networks,
            Update::Buffers(buffers) => self.buffers = buffers,
            Update::Opened { .. } | Update::Woke { .. } | Update::Newest(_) | Update::Gallery { .. } => {}
            Update::Shelf { bytes } => self.shelf = bytes,
            Update::Diagnosis { checks, .. } => self.checks = checks,
            Update::Messages { messages, .. } => self.messages = messages,
            Update::Members { members, .. } => self.members = members,
            Update::Typing { nicks, .. } => self.typing = nicks,
            Update::Found { hits, .. } | Update::Browsed { hits, .. } => self.hits = hits,
            Update::Reminder(hit) => self.reminders.push(hit),
            Update::Notice { notice, .. } => self.notices.push(notice),
            Update::Answer { answer, .. } => self.answers.push(answer),
            Update::Profiles { profiles, .. } => self.profiles = profiles,
            Update::Bots { offers, workflows, .. } => (self.offers, self.workflows) = (offers, workflows),
            Update::Enrolled { result, .. } => self.enrolled.push(result),
            Update::Uploads(uploads) => self.uploads = uploads,
            Update::Fetched { result, .. } => self.fetched.push(result),
            Update::FaceReady { link, .. } => self.face = Some(link),
            Update::Calls(calls) => {
                self.calls = calls.into_iter().next().map(|(_, view)| view).unwrap_or_default();
            }
            Update::StorageFailed(error) => panic!("{error}"),
        }
    }
}

#[test]
#[ignore = "needs FERRIXD_BIN"]
fn logs_in_over_hybrid_tls_with_every_capability_it_uses() {
    let server = Server::start(&format!(
        "{E2EE}\n[calls]\nenabled = true\n[webpush]\nenabled = true\n[account_registration]"
    ));
    let client = Client::online(&server, "alice", &["#test"]);
    let network = &client.networks[0];
    let tls = network.tls.as_ref().unwrap();
    assert_eq!(tls.version, "1.3");
    assert!(tls.hybrid, "{tls:?}");
    assert_eq!(network.account.as_deref(), Some("alice"));
    assert_eq!(network.name, "FerrixTest");
    // ferrixd 1.18 offers everything this client uses. Of two names for the
    // same, only one is asked for.
    let older = ["draft/metadata-2", "soju.im/webpush"];
    let mut used: Vec<_> = ferrix_irc::caps::KNOWN
        .iter()
        .filter(|cap| cap.support == ferrix_irc::Support::Used && !older.contains(&cap.name))
        .map(|cap| cap.name.to_owned())
        .collect();
    used.sort();
    assert_eq!(network.caps, used);
}

#[test]
#[ignore = "needs FERRIXD_BIN"]
fn speaks_irc_over_websocket() {
    let port = free_port();
    let mut server = Server::start(&format!("[web]\nbind = \"127.0.0.1:{port}\"\ntls = true\nirc = true"));
    server.tls = port;
    let mut client = Client::new(Settings::default());
    let config = NetworkConfig {
        host: "localhost".into(),
        port,
        web: "/irc".into(),
        // There is TLS anyway.
        tls: false,
        nick: "alice".into(),
        account: "alice".into(),
        ..NetworkConfig::default()
    };
    client.add_config(config, "correct horse", &["#test"]);
    client.confirm_certificate();
    client.until("online", |c| c.phase() == Phase::Online);
    client.until("the channel", |c| c.buffers.iter().any(|b| b.name == "#test" && b.joined));
    assert!(client.networks[0].tls.is_some());
    client.open("#test");
    client.write("#test", "Grüße über das Web");
    client.until("the message", |c| {
        c.messages.iter().any(|m| m.text == "Grüße über das Web" && m.delivery == Delivery::Confirmed)
    });
    client.engine.send(Command::Diagnose(client.networks[0].id));
    client.until("the checks", |c| !c.checks.is_empty());
    assert!(client.checks.iter().any(|c| c.step == ferrix_network::Step::Irc));
}

#[test]
#[ignore = "needs FERRIXD_BIN"]
fn wrong_passwords_and_methods_end_the_attempt() {
    let server = Server::start("");
    let pin = {
        let mut client = Client::online(&server, "bob", &[]);
        client.until("the pin", |c| c.networks[0].config.pin.is_some());
        client.networks[0].config.pin
    };
    let attempt = |account: &str, password: &str, method| {
        let mut client = Client::new(Settings::default());
        let config = NetworkConfig {
            host: "localhost".into(),
            port: server.tls,
            nick: "someone".into(),
            account: account.into(),
            method,
            pin,
            ..NetworkConfig::default()
        };
        client.add_config(config, password, &[]);
        client.until("a result", |c| c.phase() == Phase::Online || c.problem().is_some());
        client.problem()
    };
    for method in [Method::Scram, Method::Plain] {
        let problem = attempt("alice", "wrong", method).unwrap();
        assert!(matches!(problem, Problem::LoginRefused(_)), "{problem:?}");
    }
    assert_eq!(attempt("carol", "correct horse", Method::Plain), None);
    assert_eq!(attempt("alice", "correct horse", Method::Scram), None);
}

#[test]
#[ignore = "needs FERRIXD_BIN"]
fn two_people_talk() {
    let server = Server::start("");
    let mut alice = Client::online(&server, "alice", &["#test"]);
    let mut bob = Client::online(&server, "bob", &["#test"]);
    alice.open("#test");
    bob.open("#test");
    alice.until("both members", |c| c.members.len() == 2);
    assert_eq!(alice.members[0].prefixes, "@");

    // A message, confirmed and with the same id for both.
    alice.write("#test", "Hallo bob! 👋");
    alice.until("the echo", |c| c.find("Hallo bob! 👋").is_some_and(|m| m.delivery == Delivery::Confirmed));
    bob.until("the message", |c| c.find("Hallo bob! 👋").is_some());
    let msgid = bob.find("Hallo bob! 👋").unwrap().msgid.clone().unwrap();
    assert_eq!(alice.find("Hallo bob! 👋").unwrap().msgid.as_ref(), Some(&msgid));
    bob.until("a mention", |c| c.buffer("#test").is_some_and(|b| b.mentions == 1));
    bob.engine.send(Command::MarkRead(bob.id("#test")));
    bob.until("nothing unread", |c| c.buffer("#test").is_some_and(|b| b.unread == 0));

    // An answer with a reaction.
    bob.engine.send(Command::Typing { buffer: bob.id("#test"), active: true });
    alice.until("typing", |c| c.typing == ["bob"]);
    bob.engine.send(Command::Input {
        buffer: bob.id("#test"),
        input: input::Input::Say("Hi!".into()),
        reply_to: Some(msgid.clone()),
    });
    alice.until("the answer", |c| c.find("Hi!").is_some_and(|m| m.reply_to.as_ref() == Some(&msgid)));
    alice.until("no typing", |c| c.typing.is_empty());
    let react =
        |on| Command::React { buffer: bob.id("#test"), msgid: msgid.clone(), emoji: "👍".into(), on };
    bob.engine.send(react(true));
    alice.until("the reaction", |c| c.find("Hallo bob! 👋").is_some_and(|m| m.reactions.len() == 1));
    bob.engine.send(react(false));
    alice.until("no reaction", |c| c.find("Hallo bob! 👋").is_some_and(|m| m.reactions.is_empty()));

    // Many lines and a very long one, as one message.
    let long = format!("{}\n\n{}\nende", "ä".repeat(900), "wort ".repeat(200).trim_end());
    alice.write("#test", &long);
    bob.until("the long message", |c| c.find(&long).is_some());
    alice.until("its echo", |c| c.find(&long).is_some_and(|m| m.delivery == Delivery::Confirmed));

    // Deleting.
    let redact = Command::Redact { buffer: alice.id("#test"), msgid: msgid.clone() };
    alice.engine.send(redact);
    bob.until("the deletion", |c| c.find("Hallo bob! 👋").is_none());

    // Direct messages, and /me.
    alice.write("#test", "/msg bob geheim");
    bob.until("the direct message", |c| c.buffer("alice").is_some_and(|b| b.unread == 1));
    bob.open("alice");
    bob.until("its text", |c| c.texts() == ["geheim"]);
    bob.write("alice", "/me nickt");
    alice.until("the action", |c| {
        c.messages.iter().any(|m| m.kind == MessageKind::Action && m.text == "nickt")
    });
}

#[test]
#[ignore = "needs FERRIXD_BIN"]
fn what_was_missed_is_loaded_after_the_server_restarts() {
    let mut server = Server::start(FAST);
    let mut alice = Client::online(&server, "alice", &["#keep"]);
    let mut bob = Client::online(&server, "bob", &["#keep"]);
    alice.open("#keep");
    bob.open("#keep");
    // Registered, so that the channel outlives the restart.
    alice.write("#keep", "/raw REGISTER #keep");
    alice.write("#keep", "eins");
    bob.until("the first message", |c| c.find("eins").is_some());

    bob.engine.send(Command::Disconnect(bob.networks[0].id));
    bob.until("offline", |c| c.phase() == Phase::Offline);
    // More than two pages, so that several have to be asked for.
    server.write("#keep", (0..250).map(|i| format!("verpasst {i}")));
    bob.engine.send(Command::Connect(bob.networks[0].id));
    bob.until("what was missed", |c| c.find("verpasst 249").is_some() && c.find("verpasst 0").is_some());
    let texts = bob.texts();
    assert_eq!(texts.len(), 251, "no doubles: {texts:?}");
    assert!(texts.windows(2).skip(1).all(|w| number(w[0]) < number(w[1])), "{texts:?}");

    // Both come back by themselves.
    server.stop();
    alice.until("waiting", |c| c.phase() == Phase::Waiting);
    server.start_again();
    alice.until("online again", |c| c.phase() == Phase::Online);
    bob.until("online again", |c| c.phase() == Phase::Online);
    alice.until("joined again", |c| c.buffer("#keep").is_some_and(|b| b.joined));
    bob.until("joined again", |c| c.buffer("#keep").is_some_and(|b| b.joined));
    alice.write("#keep", "wieder da");
    bob.until("a new message", |c| c.find("wieder da").is_some());
    assert_eq!(bob.texts().len(), 252);
}

fn number(text: &str) -> i32 {
    text.rsplit(' ').next().and_then(|n| n.parse().ok()).unwrap_or(-1)
}

#[test]
#[ignore = "needs FERRIXD_BIN"]
fn a_second_device_sees_the_same() {
    let server = Server::start(FAST);
    let mut phone = Client::online(&server, "alice", &["#test"]);
    phone.open("#test");
    server.write("#test", (0..150).map(|i| format!("nr {i}")));
    phone.until("all messages", |c| c.find("nr 149").is_some());
    phone.engine.send(Command::MarkRead(phone.id("#test")));

    let mut desktop = Client::online(&server, "alice", &["#test"]);
    desktop.open("#test");
    desktop.until("the newest page", |c| c.find("nr 149").is_some());
    assert!(desktop.find("nr 0").is_none());
    desktop.until("read on the phone", |c| c.buffer("#test").is_some_and(|b| b.unread == 0));
    for _ in 0..2 {
        let before = desktop.messages.len();
        desktop.engine.send(Command::LoadOlder(desktop.id("#test")));
        desktop.until("older messages", |c| c.messages.len() > before || c.find("nr 0").is_some());
    }
    desktop.until("the start", |c| c.find("nr 0").is_some());
    assert_eq!(desktop.texts().len(), 150);

    // Sent on one, shown on both, and unread on neither.
    desktop.write("#test", "vom Desktop");
    phone.until("the message of the other device", |c| c.find("vom Desktop").is_some_and(|m| m.own));
    assert_eq!(phone.buffer("#test").unwrap().unread, 0);

    // And it can be searched.
    desktop.engine.send(Command::Search("desk in:test from:ALICE".into()));
    desktop.until("a hit", |c| c.hits.len() == 1);
}

#[test]
#[ignore = "needs FERRIXD_BIN"]
fn plaintext_needs_permission_and_sts_ends_it() {
    let server = Server::start("");
    let config = NetworkConfig {
        host: "localhost".into(),
        port: server.plain,
        tls: false,
        nick: "guest".into(),
        ..NetworkConfig::default()
    };
    let mut strict = Client::new(Settings::default());
    strict.add_config(config.clone(), "", &[]);
    strict.until("the refusal", |c| c.problem() == Some(Problem::PlaintextForbidden));

    let mut settings = Settings::default();
    settings.security.allow_plaintext = true;
    let mut lax = Client::new(settings);
    lax.add_config(config, "", &[]);
    // The server names its TLS port, and there the certificate counts.
    lax.confirm_certificate();
    lax.until("online", |c| c.phase() == Phase::Online);
    assert!(lax.networks[0].tls.is_some());
}

#[test]
#[ignore = "needs FERRIXD_BIN"]
fn everything_is_there_after_a_start_without_a_network() {
    let server = Server::start("");
    let dir = tempfile::tempdir().unwrap();
    let store = || {
        let key = ferrix_storage::Key::Raw(zeroize::Zeroizing::new([1; 32]));
        Store::open(&dir.path().join("db"), &key).unwrap()
    };
    let mut first = Client::with(store(), Settings::default());
    first.add(&server, "alice", &["#test"]);
    first.confirm_certificate();
    first.until("joined", |c| c.buffer("#test").is_some_and(|b| b.joined));
    first.open("#test");
    first.write("#test", "bleibt");
    first.until("the echo", |c| c.find("bleibt").is_some_and(|m| m.delivery == Delivery::Confirmed));
    first.engine.send(Command::Draft { buffer: first.id("#test"), text: "halb".into() });
    drop(first);
    drop(server);

    let mut second = Client::with(store(), Settings::default());
    second.until("the list", |c| c.buffer("#test").is_some());
    second.open("#test");
    second.until("the message", |c| c.texts() == ["bleibt"]);
    second.until("waiting", |c| c.phase() == Phase::Waiting);
}

#[test]
#[ignore = "needs FERRIXD_BIN"]
fn what_is_written_offline_outlasts_a_start_and_is_sent() {
    let server = Server::start("");
    let dir = tempfile::tempdir().unwrap();
    let store = || {
        let key = ferrix_storage::Key::Raw(zeroize::Zeroizing::new([1; 32]));
        Store::open(&dir.path().join("db"), &key).unwrap()
    };
    let mut bob = Client::online(&server, "bob", &["#test"]);
    bob.open("#test");
    let mut first = Client::with(store(), Settings::default());
    first.add(&server, "alice", &["#test"]);
    first.confirm_certificate();
    first.until("joined", |c| c.buffer("#test").is_some_and(|b| b.joined));
    first.open("#test");
    first.write("#test", "vorher https://x.example/bild.png");
    first.until("the echo", |c| c.messages.iter().any(|m| m.own && m.delivery == Delivery::Confirmed));
    bob.write("#test", "alice, schau mal");
    first.until("the answer", |c| c.find("alice, schau mal").is_some());

    // Bookmarks, with a reminder that is due at once.
    let id = first.find("alice, schau mal").unwrap().id;
    let bookmark = Some(Bookmark { remind: Some(1) });
    first.engine.send(Command::Bookmark { buffer: first.id("#test"), id, bookmark });
    first.until("the reminder", |c| c.reminders.len() == 1);
    first.until("the bookmark", |c| {
        c.find("alice, schau mal").is_some_and(|m| m.bookmark == Some(Bookmark { remind: None }))
    });
    for (query, hits) in [
        ("is:bookmarked", 1),
        ("is:mention from:bob", 1),
        ("has:image", 1),
        ("has:video", 0),
        ("has:link server:ferrixtest", 1),
        ("vorher server:other", 0),
        ("is:mention vorher", 0),
    ] {
        first.hits = vec![Hit { network: 0, buffer: String::new(), message: ChatMessage::default() }; 9];
        first.engine.send(Command::Search(query.into()));
        first.until(query, |c| c.hits.len() == hits);
    }

    first.engine.send(Command::Disconnect(first.networks[0].id));
    first.until("offline", |c| c.phase() == Phase::Offline);
    first.write("#test", "aus dem Zug");
    first.until("waiting", |c| c.find("aus dem Zug").is_some_and(|m| m.delivery == Delivery::Queued));
    let arrange = Arrange { folder: Some("Work".into()), mute: Some(-1), ..Arrange::default() };
    first.engine.send(Command::Arrange { buffer: first.id("#test"), arrange });
    first.until("the folder", |c| c.buffer("#test").is_some_and(|b| b.place.folder == "Work"));
    drop(first);

    let mut second = Client::with(store(), Settings::default());
    second.until("the list", |c| c.buffer("#test").is_some_and(|b| b.muted && b.place.folder == "Work"));
    second.open("#test");
    bob.until("the message", |c| c.find("aus dem Zug").is_some());
    second.until("the echo", |c| c.find("aus dem Zug").is_some_and(|m| m.delivery == Delivery::Confirmed));
    second.engine.send(Command::Browse(Browse::Bookmarks));
    second.until("the bookmark", |c| c.hits.len() == 1);
    drop(second);
    let left = store();
    let network = left.networks::<NetworkConfig>().unwrap()[0].0;
    assert!(left.outbox(network, "#test").unwrap().is_empty(), "it is sent only once");
}

/// The file says what this release offers; here is the release.
#[test]
#[ignore = "needs FERRIXD_BIN"]
fn the_server_offers_what_the_compatibility_file_says() {
    let server = Server::start("");
    let mut stream = std::net::TcpStream::connect(("127.0.0.1", server.plain)).unwrap();
    stream.write_all(b"CAP LS 302\r\nQUIT\r\n").unwrap();
    stream.set_read_timeout(Some(PATIENCE)).unwrap();
    let mut said = String::new();
    stream.read_to_string(&mut said).unwrap();
    let mut offered: Vec<&str> = said
        .lines()
        .filter(|line| line.contains(" LS "))
        .filter_map(|line| line.split_once(" :"))
        .flat_map(|(_, list)| list.split_whitespace())
        .map(|cap| cap.split('=').next().unwrap())
        .collect();
    offered.sort_unstable();

    let file = include_str!("../../../docs/compatibility/ferrixd-1.18.0.toml");
    let file: toml::Table = file.parse().unwrap();
    let list =
        |name: &str| file["capabilities"][name].as_array().unwrap().iter().map(|c| c.as_str().unwrap());
    let mut expected: Vec<&str> = list("always").chain(["sts", "soju.im/search"]).collect();
    expected.sort_unstable();
    assert_eq!(offered, expected);
    assert!(["sts", "soju.im/search"].iter().all(|cap| list("conditional").any(|c| c == *cap)));
}

/// What a program could do that is no Ferrix: a guest without TLS.
struct Raw(std::io::BufReader<std::net::TcpStream>);

impl Raw {
    fn start(server: &Server, nick: &str, caps: &str) -> Self {
        let stream = std::net::TcpStream::connect(("127.0.0.1", server.plain)).unwrap();
        stream.set_read_timeout(Some(PATIENCE)).unwrap();
        let mut raw = Self(std::io::BufReader::new(stream));
        raw.send(&format!("CAP REQ :{caps}\r\nCAP END\r\nNICK {nick}\r\nUSER {nick} 0 * :{nick}"));
        raw.until(" 001 ");
        raw
    }

    fn send(&mut self, line: &str) {
        self.0.get_mut().write_all(format!("{line}\r\n").as_bytes()).unwrap();
    }

    /// Reads up to a line with this text, and returns it.
    fn until(&mut self, text: &str) -> String {
        loop {
            let mut line = String::new();
            assert!(self.0.read_line(&mut line).unwrap() > 0, "the server hung up before {text}");
            if line.contains(text) {
                return line;
            }
        }
    }
}

#[test]
#[ignore = "needs FERRIXD_BIN"]
fn an_operator_runs_a_channel() {
    let server = Server::start("");
    let mut alice = Client::online(&server, "alice", &["#test"]);
    let mut bob = Client::online(&server, "bob", &["#test"]);
    alice.open("#test");
    bob.open("#test");
    alice.until("both members", |c| c.members.len() == 2);

    // Settings, and that they arrive.
    let on = |mode: &str, value: Option<&str>| ModeChange {
        mode: mode.into(),
        on: true,
        value: value.map(str::to_owned),
    };
    let modes = vec![on("m", None), on("k", Some("schluessel")), on("l", Some("7"))];
    alice.act("#test", Act::Change { topic: Some("Willkommen".into()), modes });
    alice.until("the topic", |c| c.buffer("#test").is_some_and(|b| b.topic == "Willkommen"));
    alice.act("#test", Act::Look);
    let is_set = |answer: &Answer| {
        matches!(answer, Answer::Channel(info) if info.key == "schluessel" && info.limit == "7"
            && info.operator && info.can_end && info.switches.iter().any(|s| s.mode == "m" && s.on))
    };
    alice.until("the settings", |c| c.answers.iter().any(is_set));

    // Only those with voice may talk now.
    bob.write("#test", "darf ich?");
    bob.until("the refusal", |c| c.messages.iter().any(|m| matches!(m.delivery, Delivery::Failed(_))));
    alice.write("#test", "/voice bob");
    bob.until("voice", |c| c.members.iter().any(|m| m.nick == "bob" && m.prefixes == "+"));
    bob.write("#test", "danke");
    alice.until("the message", |c| c.find("danke").is_some());

    // A mute for an hour: also with voice, nobody hears them. It is in the list.
    alice.write("#test", "/mute bob 1h");
    let muted = |answer: &Answer| matches!(answer, Answer::Bans { bans, .. } if bans.iter().any(|b| b.mute && b.until > 0));
    alice.until("the entry", |c| c.answers.iter().any(muted));
    alice.answers.clear();
    alice.write("#test", "/unmute bob");
    alice.until("no entry", |c| {
        c.answers.iter().any(|a| matches!(a, Answer::Bans { bans, .. } if bans.is_empty()))
    });
    alice.write("#test", "/unban bob");
    alice.until("nothing to lift", |c| {
        c.notices.iter().any(|n| matches!(n, Notice::NotBanned { mute: false, .. }))
    });

    // Out, and not in again without the key.
    let id = alice.members.iter().find(|m| m.nick == "bob").unwrap().id;
    alice.act("#test", Act::Kick { nick: "bob".into(), reason: "Pause".into(), member: Some(id) });
    bob.until("the kick", |c| c.buffer("#test").is_some_and(|b| !b.joined));
    bob.write("#test", "/join #test");
    bob.until("a question for the key", |c| c.notices.iter().any(|n| matches!(n, Notice::KeyWanted { .. })));
    bob.write("#test", "/join #test schluessel");
    bob.until("joined", |c| c.buffer("#test").is_some_and(|b| b.joined));
    // After a break, the key is still known.
    bob.reconnect();
    bob.until("joined again", |c| c.buffer("#test").is_some_and(|b| b.joined));
}

#[test]
#[ignore = "needs FERRIXD_BIN"]
fn people_have_profiles_and_can_be_ignored() {
    let server = Server::start("");
    let mut alice = Client::online(&server, "alice", &["#test"]);
    let mut bob = Client::online(&server, "bob", &["#test"]);
    alice.open("#test");
    bob.open("#test");
    let done = |answer: &Answer| matches!(answer, Answer::Done { what: "profile", .. });
    let fields = vec![("display-name".into(), "Bob B.".into()), ("color".into(), "#3366cc".into())];
    let answer = bob.ask(Question::Profile { fields }, done);
    assert!(matches!(answer, Answer::Done { outcome: Outcome::Done { .. }, .. }), "{answer:?}");
    alice.until("the profile", |c| c.profiles.get("bob").is_some_and(|p| p["display-name"] == "Bob B."));

    // Somebody who comes later gets it, too.
    let mut late = Client::online(&server, "alice2", &["#test"]);
    late.open("#test");
    late.until("the profile", |c| c.profiles.contains_key("bob"));

    let fields = vec![("color".into(), String::new()), ("bio".into(), String::new())];
    let answer = bob.ask(Question::Profile { fields }, done);
    assert!(matches!(answer, Answer::Done { outcome: Outcome::Done { .. }, .. }), "{answer:?}");
    alice.until("no color", |c| !c.profiles["bob"].contains_key("color"));

    // Away, before and after somebody looks.
    bob.engine.send(Command::Ask {
        network: bob.networks[0].id,
        question: Question::Away { reason: Some("Mittag".into()) },
    });
    alice.until("away", |c| c.members.iter().any(|m| m.nick == "bob" && m.away));
    late.engine.send(Command::Open(None));
    let mut later = Client::online(&server, "alice3", &["#test"]);
    later.open("#test");
    later.until("still away", |c| c.members.iter().any(|m| m.nick == "bob" && m.away));
    let person = |a: &Answer| matches!(a, Answer::Person(_));
    let Answer::Person(card) = alice.ask(Question::Person { nick: "bob".into() }, person) else { panic!() };
    assert!(card.found && card.secure && card.away.as_deref() == Some("Mittag"), "{card:?}");
    assert_eq!((card.account.as_deref(), card.profile["display-name"].as_str()), (Some("bob"), "Bob B."));

    // Both devices of alice.
    let devices = |a: &Answer| matches!(a, Answer::Devices { .. });
    let Answer::Devices { devices } = alice.ask(Question::Devices, devices) else { panic!() };
    assert_eq!(devices.len(), 3, "{devices:?}");
    assert!(devices[0].here && !devices[1].here && devices[0].secure, "{devices:?}");

    // Ignored, and then not any more.
    alice.write("#test", "/ignore bob");
    alice.until("the confirmation", |c| c.notices.iter().any(|n| matches!(n, Notice::Ignored { .. })));
    bob.write("#test", "hört mich jemand?");
    bob.write("#test", "/msg alice und hier?");
    later.until("the message", |c| c.find("hört mich jemand?").is_some());
    alice.write("#test", "ruhig hier");
    alice.until("only this", |c| c.texts() == ["ruhig hier"]);
    assert!(alice.buffer("bob").is_none());
    alice.write("#test", "/unignore bob");
    alice.until("both", |c| c.texts().len() == 2);
}

#[test]
#[ignore = "needs FERRIXD_BIN"]
fn channels_and_messages_are_found_on_the_server() {
    let server = Server::start(FAST);
    let mut alice = Client::online(&server, "alice", &["#test", "#kuchen"]);
    alice.write("#test", "/raw TOPIC #kuchen :Alles über Torten");
    alice.until("the topic", |c| c.buffer("#kuchen").is_some_and(|b| !b.topic.is_empty()));
    let listed = |a: &Answer| matches!(a, Answer::Channels { .. });
    let Answer::Channels { channels, .. } = alice.ask(Question::Channels { text: "torten".into() }, listed)
    else {
        panic!()
    };
    assert_eq!(channels.len(), 1);
    assert!(channels[0].joined && channels[0].name == "#kuchen" && channels[0].people == 1);

    // More than is loaded at once; the first one is only on the server.
    server.write("#test", std::iter::once("Nadel im Heu".into()).chain((0..150).map(|i| format!("heu {i}"))));
    let mut late = Client::online(&server, "alice", &["#test"]);
    late.open("#test");
    late.until("the newest page", |c| c.find("heu 149").is_some());
    late.engine.send(Command::Search("nadel in:test".into()));
    late.until("the hit", |c| c.hits.iter().any(|h| h.message.text == "Nadel im Heu"));
    let id = late.hits[0].message.id;
    for _ in 0..2 {
        late.engine.send(Command::LoadOlder(late.id("#test")));
    }
    late.until("the message itself", |c| c.find("Nadel im Heu").is_some_and(|m| m.id == id));
}

#[test]
#[ignore = "needs FERRIXD_BIN"]
fn accounts_are_made_changed_and_deleted() {
    let server = Server::start("[account_registration]");
    let pin = Client::online(&server, "bob", &[]).networks[0].config.pin;
    let config = NetworkConfig {
        host: "localhost".into(),
        port: server.tls,
        nick: "dora".into(),
        account: "dora".into(),
        pin,
        ..NetworkConfig::default()
    };
    let mut dora = Client::new(Settings::default());
    let enroll = |client: &mut Client, config: &NetworkConfig, step| {
        client.enrolled.clear();
        client.engine.send(Command::Enroll { config: config.clone(), step });
        client.until("the end", |c| !c.enrolled.is_empty());
        client.enrolled.remove(0)
    };
    let unpinned = NetworkConfig { pin: None, ..config.clone() };
    let result = enroll(&mut dora, &unpinned, Enroll::Ask);
    assert!(matches!(result, Enrolled::Failed(Problem::Certificate { .. })), "{result:?}");
    let Enrolled::Terms(terms) = enroll(&mut dora, &config, Enroll::Ask) else { panic!() };
    assert!(terms.open && terms.min_password > 0, "{terms:?}");
    let register = |password: &str| Enroll::Register {
        account: "dora".into(),
        email: String::new(),
        password: Secret::new(password),
    };
    let result = enroll(&mut dora, &config, register("x"));
    assert!(
        matches!(&result, Enrolled::Answer(Outcome::Refused { code, .. }) if code == "WEAK_PASSWORD"),
        "{result:?}"
    );
    let result = enroll(&mut dora, &config, register("ganz-geheim-1"));
    assert!(matches!(&result, Enrolled::Answer(Outcome::Done { code }) if code == "SUCCESS"), "{result:?}");

    dora.add_config(config, "ganz-geheim-1", &["#test"]);
    // (The account is known before the login is complete.)
    dora.until("logged in", |c| {
        c.networks.first().is_some_and(|n| n.phase == Phase::Online && n.account.as_deref() == Some("dora"))
    });
    let done = |a: &Answer| matches!(a, Answer::Done { .. });
    let change =
        |old: &str| Question::ChangePassword { old: Secret::new(old), new: Secret::new("ganz-neu-22") };
    let answer = dora.ask(change("falsch"), done);
    assert!(
        matches!(&answer, Answer::Done { outcome: Outcome::Refused { code, .. }, .. } if code == "INVALID_PASSWORD"),
        "{answer:?}"
    );
    let answer = dora.ask(change("ganz-geheim-1"), done);
    assert!(matches!(&answer, Answer::Done { outcome: Outcome::Done { .. }, .. }), "{answer:?}");
    // The new one is used from now on.
    dora.reconnect();
    dora.until("logged in again", |c| c.phase() == Phase::Online);
    let answer = dora.ask(Question::EndLogins, done);
    assert!(matches!(&answer, Answer::Done { outcome: Outcome::Done { .. }, .. }), "{answer:?}");
    let answer = dora.ask(Question::DeleteAccount { password: Secret::new("ganz-neu-22") }, done);
    assert!(matches!(&answer, Answer::Done { outcome: Outcome::Done { .. }, .. }), "{answer:?}");
    dora.until("a guest", |c| c.networks[0].config.account.is_empty());
}

#[test]
#[ignore = "needs FERRIXD_BIN"]
fn bots_offer_commands_and_answer_them() {
    let server = Server::start("");
    let mut alice = Client::online(&server, "alice", &["#test"]);
    alice.open("#test");
    let caps = "message-tags batch echo-message draft/bot-cmds draft/bot-tools";
    let mut bot = Raw::start(&server, "helper", caps);
    bot.send("JOIN #test");
    alice.until("the bot", |c| c.members.len() == 2);
    alice.engine.send(Command::WantCommands(alice.id("#test")));
    bot.until("+draft/bot-cmds-query");
    // {"commands":[{"name":"echo","contexts":["public"],"options":[{"name":"text","type":"string"}]}]}
    let list = "eyJjb21tYW5kcyI6W3sibmFtZSI6ImVjaG8iLCJjb250ZXh0cyI6WyJwdWJsaWMiXSwib3B0aW9ucyI6W3sibmFtZSI6InRleHQiLCJ0eXBlIjoic3RyaW5nIn1dfV19";
    bot.send(&format!("@+draft/bot-cmds={list} TAGMSG alice"));
    alice.until("the commands", |c| c.offers.iter().any(|o| o.written == "echo"));
    let call = bots::read_call(&alice.offers, "echo hallo zusammen").unwrap();
    alice.engine.send(Command::CallBot { buffer: alice.id("#test"), call });
    let line = bot.until("+draft/bot-cmd=");
    let msgid = line.split("msgid=").nth(1).unwrap().split([';', ' ']).next().unwrap();
    alice.until("the call", |c| {
        c.messages.iter().any(|m| m.kind == MessageKind::Call && m.text == "/echo text:\"hallo zusammen\"")
    });
    bot.send(&format!("@+draft/reply={msgid} PRIVMSG #test :hallo zusammen"));
    alice.until("the answer", |c| c.find("hallo zusammen").is_some_and(|m| m.reply_to.is_some()));
}

#[test]
#[ignore = "needs FERRIXD_BIN"]
fn what_happened_is_in_the_history() {
    let server = Server::start("");
    let mut alice = Client::online(&server, "alice", &["#test"]);
    alice.open("#test");
    alice.write("#test", "/topic Neues Thema");
    alice.until("the topic", |c| c.buffer("#test").is_some_and(|b| b.topic == "Neues Thema"));
    let mut later = Client::online(&server, "alice", &["#test"]);
    later.open("#test");
    later.until("the change", |c| {
        c.messages.iter().any(|m| m.kind == MessageKind::Event(EventKind::Topic) && m.text == "Neues Thema")
    });
}

#[test]
#[ignore = "needs FERRIXD_BIN"]
fn files_are_shared_encrypted() {
    let port = free_port();
    let files = format!(
        r#"
        [web]
        bind = "127.0.0.1:{port}"
        public_url = "https://localhost:{port}"
        [filehost]
        enabled = true
        max_bytes = 100000
        [filehost.storage]
        kind = "local"
        path = "uploads"
        "#
    );
    let server = Server::start(&files);
    let mut alice = Client::online(&server, "alice", &["#test"]);
    let mut bob = Client::online(&server, "bob", &["#test"]);
    alice.open("#test");
    bob.open("#test");
    let purpose =
        |voice: Option<&str>| Purpose::Message { buffer: alice.id("#test"), voice: voice.map(str::to_owned) };
    let content: Vec<u8> = (0..50_000u32).map(|n| (n % 251) as u8).collect();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Bericht über alles.pdf");
    std::fs::write(&path, &content).unwrap();
    let (message, voice) = (purpose(None), purpose(Some("1500.0gv")));

    alice.engine.send(Command::Upload { source: Source::Path(path), purpose: message.clone() });
    let is_file = |m: &Arc<ChatMessage>| m.text.contains("#fxe1.f.");
    bob.until("the link", |c| c.messages.iter().any(is_file));
    alice.until("no upload", |c| c.uploads.is_empty() && c.messages.iter().any(is_file));
    let link = bob.messages.iter().find(|m| is_file(m)).unwrap().text.clone();
    let downloads = tempfile::tempdir().unwrap();
    let network = bob.networks[0].id;
    let want = Want::Save(downloads.path().into());
    bob.engine.send(Command::Fetch { network, link: link.clone(), want });
    bob.until("the file", |c| !c.fetched.is_empty());
    let Ok(Fetched::Saved(saved)) = bob.fetched.remove(0) else { panic!("{:?}", bob.fetched) };
    assert_eq!(saved.file_name().unwrap(), "Bericht über alles.pdf");
    assert_eq!(std::fs::read(saved).unwrap(), content);

    // What the server has does not show what is in it, and a wrong key does
    // not open it.
    let stored = walk(&server.dir.path().join("uploads"));
    assert!(!stored.is_empty());
    for file in stored {
        assert!(!std::fs::read(file).unwrap().windows(64).any(|part| content.starts_with(part)));
    }
    let (start, _) = link.rsplit_once('.').unwrap();
    let link = format!("{start}.{}", "A".repeat(43));
    bob.engine.send(Command::Fetch { network, link, want: Want::Content });
    bob.until("a refusal", |c| !c.fetched.is_empty());
    assert_eq!(bob.fetched.remove(0).unwrap_err().why, "damaged");

    // A voice message keeps its waveform.
    let data = Arc::new(b"OggS not really".to_vec());
    let source = Source::Data { name: "voice.ogg".into(), mime: "audio/ogg".into(), data };
    alice.engine.send(Command::Upload { source, purpose: voice });
    bob.until("the voice", |c| c.messages.iter().any(|m| m.voice.as_deref() == Some("1500.0gv")));

    // Too large for the server. It stays until it is discarded.
    let data = Arc::new(vec![7; 200_000]);
    let source = Source::Data { name: "x".into(), mime: String::new(), data };
    alice.engine.send(Command::Upload { source, purpose: message });
    alice.until("a problem", |c| c.uploads.iter().any(|u| u.problem.is_some()));
    assert_eq!(alice.uploads[0].problem.as_ref().unwrap().why, "too-large");
    alice.engine.send(Command::CancelUpload(alice.uploads[0].id));
    alice.until("nothing", |c| c.uploads.is_empty());

    // A face.
    let data = ferrix_files::picture::from_pixels(300, 200, vec![200; 300 * 200 * 4]).unwrap();
    let source = Source::Data { name: "me.png".into(), mime: "image/png".into(), data: Arc::new(data) };
    alice.engine.send(Command::Upload { source, purpose: Purpose::Face { network: alice.networks[0].id } });
    alice.until("the face", |c| c.face.is_some());
    bob.engine.send(Command::Fetch { network, link: alice.face.clone().unwrap(), want: Want::Face(64) });
    bob.until("the picture", |c| !c.fetched.is_empty());
    let Ok(Fetched::Picture { picture, .. }) = &bob.fetched[0] else { panic!("{:?}", bob.fetched) };
    assert_eq!((picture.width, picture.height), (64, 64));
}

fn walk(dir: &std::path::Path) -> Vec<PathBuf> {
    let entries = std::fs::read_dir(dir).unwrap().map(|entry| entry.unwrap().path());
    entries.flat_map(|path| if path.is_dir() { walk(&path) } else { vec![path] }).collect()
}

const E2EE: &str = "[e2ee]\nenabled = true";

impl Client {
    fn status(&self) -> KeyStatus {
        self.networks.first().map_or(KeyStatus::Off, |n| n.keys.status)
    }

    fn encrypts(&self, key: &str) -> bool {
        self.buffer(key).is_some_and(|b| b.secrecy.on)
    }

    fn encrypt(&self, conversation: &str, on: bool) {
        let question = Question::Encrypt { conversation: conversation.into(), on };
        self.engine.send(Command::Ask { network: self.networks[0].id, question });
    }

    fn seal_of(&self, text: &str) -> Option<Seal> {
        self.find(text)?.sealed.as_ref().map(|sealed| sealed.seal)
    }

    fn keys(&mut self, question: KeyQuestion, what: &str) -> Outcome {
        let fits = |a: &Answer| matches!(a, Answer::Done { what: w, .. } if *w == what);
        match self.ask(Question::Keys(question), fits) {
            Answer::Done { outcome, .. } => outcome,
            _ => unreachable!(),
        }
    }

    fn key_devices(&mut self) -> Vec<OwnDevice> {
        let fits = |a: &Answer| matches!(a, Answer::KeyDevices { .. });
        match self.ask(Question::Keys(KeyQuestion::Devices), fits) {
            Answer::KeyDevices { devices } => devices,
            _ => unreachable!(),
        }
    }

    fn query(&mut self, nick: &str) {
        self.write("", &format!("/query {nick}"));
        self.until("the conversation", |c| c.buffer(nick).is_some());
        self.open(nick);
    }
}

#[test]
#[ignore = "needs FERRIXD_BIN"]
fn two_people_write_encrypted() {
    let server = Server::start(E2EE);
    let mut alice = Client::online(&server, "alice", &["#test"]);
    let mut bob = Client::online(&server, "bob", &["#test"]);
    for client in [&mut alice, &mut bob] {
        client.until("the keys", |c| c.status() == KeyStatus::Ready);
    }
    // In a direct conversation that only one of them turns on.
    alice.query("bob");
    alice.encrypt("bob", true);
    // At once: nothing may slip through while it is being turned on.
    alice.write("bob", "Geheim \u{1f511}");
    alice.until("encryption", |c| c.encrypts("bob"));
    alice
        .until("the echo", |c| c.find("Geheim \u{1f511}").is_some_and(|m| m.delivery == Delivery::Confirmed));
    assert_eq!(alice.seal_of("Geheim \u{1f511}"), Some(Seal::Verified));
    bob.until("the conversation", |c| c.buffer("alice").is_some());
    bob.open("alice");
    bob.until("the message", |c| c.seal_of("Geheim \u{1f511}") == Some(Seal::Known));
    bob.until("encryption", |c| c.encrypts("alice"));
    bob.until("the notice", |c| {
        c.notices
            .iter()
            .any(|n| matches!(n, Notice::Mentioned { message, .. } if message.text.starts_with("Geheim")))
    });
    // An answer, a reaction and a long text go back encrypted as well.
    let msgid = bob.find("Geheim \u{1f511}").unwrap().msgid.clone().unwrap();
    let input = input::parse("/me antwortet").unwrap();
    bob.engine.send(Command::Input { buffer: bob.id("alice"), input, reply_to: Some(msgid.clone()) });
    bob.engine.send(Command::React {
        buffer: bob.id("alice"),
        msgid: msgid.clone(),
        emoji: "👍".into(),
        on: true,
    });
    let long = "Zeile mit Worten\n".repeat(200);
    bob.write("alice", &long);
    alice.until("the answer", |c| {
        c.find("antwortet")
            .is_some_and(|m| m.kind == MessageKind::Action && m.reply_to.as_ref() == Some(&msgid))
    });
    alice.until("the reaction", |c| c.find("Geheim \u{1f511}").is_some_and(|m| m.reactions.len() == 1));
    let whole = |c: &Client| {
        let parts = c.messages.iter().filter(|m| m.text.contains("Zeile mit"));
        parts.map(|m| m.text.as_str()).collect::<String>()
    };
    alice.until("the long text", |c| whole(c).trim_end() == long.trim_end());

    // The server has seen nothing of it.
    drop(bob);
    let files = walk(server.dir.path());
    assert!(!files.is_empty());
    for path in files {
        let bytes = std::fs::read(&path).unwrap();
        for word in ["Geheim", "antwortet", "Zeile mit"] {
            assert!(!bytes.windows(word.len()).any(|w| w == word.as_bytes()), "{word} in {}", path.display());
        }
    }

    // What the person typed by hand does not slip through.
    alice.write("bob", "/raw PRIVMSG bob :readable");
    alice.until("the refusal", |c| {
        c.notices.iter().any(|n| matches!(n, Notice::NotEncrypted { code: "raw", .. }))
    });
}

#[test]
#[ignore = "needs FERRIXD_BIN"]
fn a_channel_can_ask_for_encryption() {
    let mut server = Server::start(E2EE);
    let mut alice = Client::online(&server, "alice", &["#test"]);
    let mut bob = Client::online(&server, "bob", &["#test"]);
    for client in [&mut alice, &mut bob] {
        client.until("the keys", |c| c.status() == KeyStatus::Ready);
        client.open("#test");
    }
    let change = ModeChange { mode: "E".into(), on: true, value: None };
    alice.act("#test", Act::Change { topic: None, modes: vec![change] });
    for client in [&mut alice, &mut bob] {
        client.until("encryption", |c| c.buffer("#test").is_some_and(|b| b.secrecy.on && b.secrecy.required));
    }
    alice.write("#test", "Nur für uns");
    bob.until("the message", |c| c.seal_of("Nur für uns") == Some(Seal::Known));
    let readers = alice.ask(
        Question::Keys(KeyQuestion::Readers {
            conversation: "#test".into(),
            accounts: vec![],
            without: vec![],
        }),
        |a| matches!(a, Answer::Readers { .. }),
    );
    let Answer::Readers { readers, complete: true, .. } = readers else { panic!("{readers:?}") };
    assert_eq!((readers[0].account.as_str(), readers[0].devices), ("bob", 1));

    // The same number on both sides; comparing it changes the next message.
    let number = |client: &mut Client, account: &str| {
        let question = Question::Keys(KeyQuestion::Safety { account: account.into() });
        match client.ask(question, |a| matches!(a, Answer::Safety { .. })) {
            Answer::Safety { safety: Some(safety), .. } => safety,
            other => panic!("{other:?}"),
        }
    };
    let (theirs, mine) = (number(&mut alice, "bob"), number(&mut bob, "alice"));
    assert_eq!(theirs.number, mine.number);
    let trust = KeyQuestion::Trust { account: "alice".into(), public: mine.key, verified: true };
    bob.keys(trust, "key-trust");
    alice.write("#test", "Verglichen");
    bob.until("the message", |c| c.seal_of("Verglichen") == Some(Seal::Verified));

    // After a start of the server everything goes on.
    server.stop();
    alice.until("offline", |c| c.phase() != Phase::Online);
    bob.until("offline", |c| c.phase() != Phase::Online);
    // What waits for the connection is encrypted like everything else.
    alice.write("#test", "Aus dem Tunnel");
    server.start_again();
    bob.until("what waited", |c| c.find("Aus dem Tunnel").is_some());
    assert!(matches!(bob.seal_of("Aus dem Tunnel"), Some(Seal::Known | Seal::Verified)));
    for client in [&mut alice, &mut bob] {
        client.until("the keys", |c| c.status() == KeyStatus::Ready);
        client.until("joined", |c| c.buffer("#test").is_some_and(|b| b.joined));
        client.until("the members", |c| c.members.len() == 2);
    }
    bob.write("#test", "Wieder da");
    alice.until("the message", |c| c.seal_of("Wieder da") == Some(Seal::Known));
    assert_eq!(alice.messages.iter().filter(|m| m.text == "Verglichen").count(), 1);
}

#[test]
#[ignore = "needs FERRIXD_BIN"]
fn a_second_device_is_approved() {
    let server = Server::start(E2EE);
    let mut bob = Client::online(&server, "bob", &[]);
    let mut first = Client::online(&server, "alice", &[]);
    first.until("the keys", |c| c.status() == KeyStatus::Ready);
    bob.until("the keys", |c| c.status() == KeyStatus::Ready);
    let mut second = Client::online(&server, "alice", &[]);
    second.until("a code", |c| c.status() == KeyStatus::Pending && c.networks[0].keys.code.is_some());
    first.until("the other device", |c| c.networks[0].keys.waiting == 1);
    assert!(first.notices.contains(&Notice::DeviceWaits));
    let code = second.networks[0].keys.code.clone().unwrap();
    let device = first.key_devices().into_iter().find(|d| d.state == DeviceState::Pending).unwrap().device;
    let approve = |code: &str| KeyQuestion::Approve { device: device.clone(), code: code.into() };
    let done = |code: &str| Outcome::Done { code: code.into() };
    assert_eq!(first.keys(approve("ABCD"), "key-approve"), done("wrong-code"));
    assert_eq!(first.keys(approve(&code), "key-approve"), done("done"));
    second.until("the approval", |c| c.status() == KeyStatus::Ready);

    // Both read what somebody writes, and what the other one writes.
    bob.query("alice");
    bob.encrypt("alice", true);
    bob.until("encryption", |c| c.encrypts("alice"));
    bob.write("alice", "An beide");
    for client in [&mut first, &mut second] {
        client.until("the conversation", |c| c.buffer("bob").is_some());
        client.open("bob");
        client.until("the message", |c| c.seal_of("An beide").is_some_and(Seal::is_open));
    }
    second.write("bob", "Vom zweiten");
    first.until("the own message", |c| c.seal_of("Vom zweiten") == Some(Seal::Verified));

    // With a new key, others stop until somebody has looked.
    second.keys(KeyQuestion::Reset, "key-reset");
    first.until("the end", |c| c.status() != KeyStatus::Ready);
    bob.write("alice", "Bist du es?");
    bob.until("the warning", |c| {
        c.find("Bist du es?")
            .is_some_and(|m| matches!(m.delivery, Delivery::Unsealed { code: "changed", .. }))
    });
}

#[test]
#[ignore = "needs FERRIXD_BIN"]
fn the_server_takes_an_address_to_push_to() {
    let server = Server::start("[webpush]\nenabled = true");
    let mut alice = Client::online(&server, "alice", &[]);
    alice.until("the key of the server", |c| c.networks[0].push_key.is_some());
    let network = alice.networks[0].id;
    let to = |n: u8| {
        // Any point of the curve will do: that of the standard.
        let keys = "p256dh=BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4;auth=BTBZMqHH6r4Tts7J_aSIgg";
        Some(ferrix_core::Subscription { endpoint: format!("https://push.invalid/{n}"), keys: keys.into() })
    };
    alice.engine.send(Command::Push { network, to: to(1) });
    alice.until("the agreement", |c| c.networks[0].pushed);
    alice.engine.send(Command::Push { network, to: to(2) });
    alice.until("nothing", |c| !c.networks[0].pushed);
    alice.until("another agreement", |c| c.networks[0].pushed);
    // Every connection renews it.
    alice.reconnect();
    alice.until("the renewal", |c| c.phase() == Phase::Online && c.networks[0].pushed);
    alice.engine.send(Command::Push { network, to: None });
    alice.until("the end", |c| !c.networks[0].pushed);
    assert!(!alice.notices.iter().any(|n| matches!(n, Notice::Refused(_))), "{:?}", alice.notices);
}
