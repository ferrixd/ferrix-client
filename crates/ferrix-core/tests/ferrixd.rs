//! The engine against a real ferrixd.
//!
//! `FERRIXD_BIN` names the server to test with:
//!
//! ```sh
//! cargo xtask test --suite ferrixd
//! ```

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::io::{Read as _, Write as _};
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::{Child, Command as Process, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ferrix_auth::{Method, Secret};
use ferrix_core::{
    BufferId, BufferView, ChatMessage, Command, Delivery, Engine, Member, MessageKind, NetworkConfig,
    NetworkView, Notice, Phase, Problem, Update, input,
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
    notices: Vec<Notice>,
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
            notices: vec![],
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
        self.engine.send(Command::AddNetwork { config, password: Secret::new(password), channels });
    }

    fn confirm_certificate(&mut self) {
        self.until("the certificate", |c| matches!(c.problem(), Some(Problem::Certificate { .. })));
        let Some(Problem::Certificate { fingerprint: Some(fingerprint), .. }) = self.problem() else {
            panic!("no fingerprint")
        };
        self.engine.send(Command::AcceptCertificate { id: self.networks[0].id, fingerprint });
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
                "waited too long for {what}\n{:#?}\n{:?}\n{:?}",
                self.networks,
                self.texts(),
                self.notices
            );
        }
    }

    fn apply(&mut self, update: Update) {
        match update {
            Update::Networks(networks) => self.networks = networks,
            Update::Buffers(buffers) => self.buffers = buffers,
            Update::Opened { .. } => {}
            Update::Messages { messages, .. } => self.messages = messages,
            Update::Members { members, .. } => self.members = members,
            Update::Typing { nicks, .. } => self.typing = nicks,
            Update::Found { hits, .. } => self.hits = hits,
            Update::Notice { notice, .. } => self.notices.push(notice),
            Update::StorageFailed(error) => panic!("{error}"),
        }
    }
}

#[test]
#[ignore = "needs FERRIXD_BIN"]
fn logs_in_over_hybrid_tls_with_every_capability_it_uses() {
    let server = Server::start("");
    let client = Client::online(&server, "alice", &["#test"]);
    let network = &client.networks[0];
    let tls = network.tls.as_ref().unwrap();
    assert_eq!(tls.version, "1.3");
    assert!(tls.hybrid, "{tls:?}");
    assert_eq!(network.account.as_deref(), Some("alice"));
    assert_eq!(network.name, "FerrixTest");
    // ferrixd 1.18 offers everything this client uses.
    let mut used: Vec<_> = ferrix_irc::caps::KNOWN
        .iter()
        .filter(|cap| cap.support == ferrix_irc::Support::Used)
        .map(|cap| cap.name.to_owned())
        .collect();
    used.sort();
    assert_eq!(network.caps, used);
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
    assert_eq!(desktop.buffer("#test").unwrap().unread, 0, "read on the phone");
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
