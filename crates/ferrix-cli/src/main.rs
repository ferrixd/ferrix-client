//! Ferrix in the terminal, for scripts and tests.

mod args;

use std::collections::{HashSet, VecDeque};
use std::io::{BufRead as _, IsTerminal as _, Write as _};
use std::process::ExitCode;
use std::time::Duration;

use ferrix_auth::{Method, Secret};
use ferrix_core::{
    Answer, BufferId, BufferKind, BufferView, Certify, ChatMessage, Command, Delivery, Engine, EventKind,
    MessageKind, NetworkView, Notice, Phase, Problem, Seal, Update, input,
};
use ferrix_irc::{format, time};
use ferrix_network::PostQuantum;
use ferrix_settings::Settings;
use ferrix_storage::Store;
use tokio::sync::mpsc;
use tokio::time::Instant;

use args::{Args, Request};

/// How long the program waits at the end for the server to confirm.
const LAST_WAIT: Duration = Duration::from_secs(30);

fn main() -> ExitCode {
    let args = match args::parse(std::env::args().skip(1)) {
        Ok(Request::Run(args)) => *args,
        Ok(Request::Help) => {
            print(args::USAGE);
            return ExitCode::SUCCESS;
        }
        Ok(Request::Version) => {
            print(concat!("ferrix-cli ", env!("CARGO_PKG_VERSION"), "\n"));
            return ExitCode::SUCCESS;
        }
        Err(error) => {
            eprintln!("{error}\n\n{}", args::USAGE);
            return ExitCode::from(2);
        }
    };
    if let Ok(filter) = tracing_subscriber::EnvFilter::try_from_env("FERRIX_LOG") {
        tracing_subscriber::fmt().with_env_filter(filter).with_writer(std::io::stderr).init();
    }
    match run(args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

/// Writes to the standard output. Whoever reads it may be gone.
fn print(text: &str) {
    let _ = std::io::stdout().write_all(text.as_bytes());
}

fn run(args: Args) -> Result<(), String> {
    let Args { config, channels, require_pq, certificate, proxy } = args;
    let password = std::env::var("FERRIX_PASSWORD").unwrap_or_default();
    let needed = match config.method {
        Method::External => false,
        Method::Token => true,
        _ => !config.account.is_empty(),
    };
    if needed && password.is_empty() {
        return Err("FERRIX_PASSWORD is not set".into());
    }
    let mut settings = Settings::default();
    settings.security.allow_plaintext = !config.tls;
    settings.network.proxy = proxy;
    if require_pq {
        settings.security.post_quantum = PostQuantum::Require;
    }
    let store = Store::in_memory().map_err(|e| e.to_string())?;
    let (engine, updates) = Engine::start_without_keys(store, settings).map_err(|e| e.to_string())?;
    let first = channels.first().cloned();
    let certificate = certificate.map_or(Certify::Keep, Certify::Use);
    engine.send(Command::AddNetwork { config, password: Secret::new(password), channels, certificate });

    // Reading from the standard input cannot be interrupted, so it has a
    // thread of its own, which ends with the program.
    let (to_send, lines) = mpsc::channel(64);
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            if to_send.blocking_send(line).is_err() {
                return;
            }
        }
    });
    let runtime =
        tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| e.to_string())?;
    let mut terminal = Terminal {
        engine,
        first,
        network: None,
        buffers: Vec::new(),
        open: None,
        waiting: VecDeque::new(),
        sending: None,
        newest: 0,
        shown: HashSet::new(),
        failed: false,
    };
    runtime.block_on(terminal.run(updates, lines))
}

struct Terminal {
    engine: Engine,
    /// The channel that lines go to at first.
    first: Option<String>,
    network: Option<NetworkView>,
    buffers: Vec<BufferView>,
    open: Option<BufferId>,
    /// Lines from before there was somewhere to send them to.
    waiting: VecDeque<String>,
    /// The line that is on its way, and the newest local id before it.
    sending: Option<(String, i64)>,
    newest: i64,
    shown: HashSet<i64>,
    /// Whether a line did not get through.
    failed: bool,
}

impl Terminal {
    async fn run(
        &mut self,
        mut updates: mpsc::UnboundedReceiver<Update>,
        mut lines: mpsc::Receiver<String>,
    ) -> Result<(), String> {
        let mut deadline = None;
        loop {
            // The first channel is open once everything before it has worked.
            let ready = self.open.is_some() && self.first.is_none();
            let done = ready && deadline.is_some() && self.waiting.is_empty() && self.sending.is_none();
            if done {
                return if self.failed { Err("Not everything was sent.".into()) } else { Ok(()) };
            }
            tokio::select! {
                update = updates.recv() => self.update(update.ok_or("the engine has stopped")?)?,
                line = lines.recv(), if deadline.is_none() => match line {
                    Some(line) => self.waiting.push_back(line),
                    None => deadline = Some(Instant::now() + LAST_WAIT),
                },
                () = tokio::time::sleep_until(deadline.unwrap_or_else(Instant::now)), if deadline.is_some() => {
                    return Err("The server has not confirmed everything.".into());
                }
            }
            let left = self.waiting.len();
            self.send_waiting();
            // The server gets the time for each line, not for all of them.
            if deadline.is_some() && self.waiting.len() < left {
                deadline = Some(Instant::now() + LAST_WAIT);
            }
        }
    }

    fn update(&mut self, update: Update) -> Result<(), String> {
        match update {
            Update::Networks(networks) => self.networks(networks)?,
            Update::Buffers(buffers) => self.buffers(buffers),
            Update::Opened { buffer, .. } => {
                self.open = Some(buffer);
            }
            Update::Messages { buffer, messages, .. } => {
                let arrived = self.sending.as_ref().is_some_and(|(text, before)| {
                    // A long line can become several messages.
                    let mut own =
                        messages.iter().filter(|m| m.own && m.id > *before && text.contains(&m.text));
                    own.clone().next().is_some() && own.all(|m| !m.delivery.is_waiting())
                });
                if arrived {
                    self.sending = None;
                }
                self.newest = messages.iter().map(|m| m.id).fold(self.newest, i64::max);
                for message in messages {
                    self.message(&buffer, &message);
                }
            }
            Update::Notice { notice, .. } => notice_line(&notice),
            Update::Answer { answer, .. } => answer_lines(&answer),
            Update::StorageFailed(error) => return Err(error),
            Update::Members { .. }
            | Update::Typing { .. }
            | Update::Found { .. }
            | Update::Browsed { .. }
            | Update::Reminder(_)
            | Update::Woke { .. }
            | Update::Gallery { .. }
            | Update::Shelf { .. }
            | Update::Diagnosis { .. }
            | Update::Newest(_)
            | Update::Profiles { .. }
            | Update::Bots { .. }
            | Update::Uploads(_)
            | Update::Calls(_)
            | Update::Fetched { .. }
            | Update::FaceReady { .. }
            | Update::Enrolled { .. } => {}
        }
        Ok(())
    }

    fn networks(&mut self, networks: Vec<NetworkView>) -> Result<(), String> {
        let Some(network) = networks.into_iter().next() else { return Ok(()) };
        let before = self.network.as_ref();
        if let Some(problem) = &network.problem
            && before.is_none_or(|b| b.problem.as_ref() != Some(problem))
        {
            let text = describe(problem);
            if problem.is_permanent() {
                return Err(text);
            }
            eprintln!("* {text}");
        }
        if network.phase == Phase::Online && before.is_none_or(|b| b.phase != Phase::Online) {
            let security = match &network.tls {
                Some(tls) => format!("TLS {}, {}, {}", tls.version, tls.group, tls.cipher),
                None => "without TLS: everybody on the way can read along".to_owned(),
            };
            let account =
                network.account.as_ref().map_or_else(|| "a guest".to_owned(), |a| format!("account {a}"));
            eprintln!("* Connected as {} ({account}); {security}", network.nick);
            if self.first.is_none() && self.open.is_none() {
                let server = BufferId { network: network.id, key: String::new() };
                self.engine.send(Command::Open(Some(server)));
            }
        }
        self.network = Some(network);
        Ok(())
    }

    fn buffers(&mut self, buffers: Vec<BufferView>) {
        if let Some(first) = &self.first
            && let Some(buffer) = buffers.iter().find(|b| b.joined && b.name.eq_ignore_ascii_case(first))
        {
            self.engine.send(Command::Open(Some(buffer.id.clone())));
            self.first = None;
        }
        self.buffers = buffers;
    }

    /// Sends the next line. The one before may open another conversation, so
    /// it has to be dealt with first.
    fn send_waiting(&mut self) {
        let Some(open) = &self.open else { return };
        let online = self.network.as_ref().is_some_and(|n| n.phase == Phase::Online);
        if self.sending.is_some() || !online || self.first.is_some() {
            return;
        }
        while let Some(line) = self.waiting.pop_front() {
            if line.trim().is_empty() {
                continue;
            }
            match input::parse(&line) {
                Ok(input) => {
                    let says = match &input {
                        input::Input::Say(text) | input::Input::Action(text) => Some(text.clone()),
                        _ => None,
                    };
                    let sends = match &input {
                        input::Input::Query(_, text) if !text.is_empty() => Some(text.clone()),
                        _ => says.clone(),
                    };
                    if says.is_some() && self.kind(open) == Some(BufferKind::Server) {
                        eprintln!("! This is not a conversation. Use /join or /msg.");
                        continue;
                    }
                    self.sending = sends.map(|text| (text, self.newest));
                    self.engine.send(Command::Input { buffer: open.clone(), input, reply_to: None });
                    return;
                }
                Err(error) => {
                    let text = match error {
                        input::InputError::UnknownCommand(name) => format!("there is no command /{name}"),
                        input::InputError::SeveralLines => "a command has one line".to_owned(),
                        input::InputError::Incomplete(name) => format!("/{name} is incomplete"),
                    };
                    eprintln!("! {text}");
                    self.failed = true;
                }
            }
        }
    }

    fn kind(&self, id: &BufferId) -> Option<BufferKind> {
        self.buffers.iter().find(|b| b.id == *id).map(|b| b.kind)
    }

    fn message(&mut self, buffer: &BufferId, message: &ChatMessage) {
        match &message.delivery {
            Delivery::Sending | Delivery::Queued | Delivery::Unknown => return,
            Delivery::Failed(reason) => {
                if self.shown.insert(message.id) {
                    eprintln!("! not sent: {reason}");
                    self.failed = true;
                }
                return;
            }
            Delivery::Unsealed { code, who } => {
                if self.shown.insert(message.id) {
                    eprintln!("! not sent, because it cannot be encrypted: {code} {who}");
                    self.failed = true;
                }
                return;
            }
            Delivery::Confirmed | Delivery::Sent => {}
        }
        let seal = message.sealed.as_ref().map(|sealed| sealed.seal);
        if seal == Some(Seal::Waiting) {
            return;
        }
        // At the terminal, the own line is already there.
        if !self.shown.insert(message.id) || (message.own && std::io::stdin().is_terminal()) {
            return;
        }
        let name = self.buffers.iter().find(|b| b.id == *buffer).map_or("", |b| b.name.as_str());
        let text = match seal {
            Some(seal) if !seal.is_open() => "(encrypted, and cannot be read here)".to_owned(),
            _ => format::to_plain(&message.text),
        };
        let text = text.replace('\n', "\n    ");
        let nick = format::clean(&message.nick);
        let time = time::render(message.time);
        let line = match message.kind {
            MessageKind::Text => format!("<{nick}> {text}"),
            MessageKind::Notice => format!("-{nick}- {text}"),
            MessageKind::Call => format!("* {nick} {text}"),
            MessageKind::Action => format!("* {nick} {text}"),
            MessageKind::Event(kind) => match kind {
                EventKind::Join => format!("* {nick} joined"),
                EventKind::Part => format!("* {nick} left {text}"),
                EventKind::Quit => format!("* {nick} quit {text}"),
                EventKind::Kick => format!("* {nick} removed {text}"),
                EventKind::Nick => format!("* {nick} is now {text}"),
                EventKind::Topic => format!("* {nick} changed the topic to {text}"),
                EventKind::Mode => format!("* {nick} set {text}"),
                EventKind::Rename => format!("* {nick} renamed the channel to {text}"),
                EventKind::Info | EventKind::Work => text,
                EventKind::Invite => format!("* {nick} invited {text}"),
                EventKind::Wallops => format!("! {nick}: {text}"),
            },
        };
        print(&format!("{time} {name} {line}\n"));
    }
}

fn notice_line(notice: &Notice) {
    let clean = format::clean;
    match notice {
        // The message itself is shown.
        Notice::Mentioned { .. } => {}
        Notice::Refused(text) => eprintln!("! {}", format::to_plain(text)),
        Notice::Invited { by, channel } => eprintln!("* {} invites you to {}", clean(by), clean(channel)),
        Notice::Wallops { by, text } => eprintln!("! {by} to everybody: {text}"),
        Notice::KeyWanted { channel } => {
            eprintln!("! {0} needs a key: /join {0} <key>", clean(channel));
        }
        Notice::NotBanned { who, channel, mute } => {
            eprintln!("! {who} is not {} in {}", if *mute { "muted" } else { "banned" }, clean(channel));
        }
        Notice::NotEncrypted { code, who } => {
            eprintln!("! not sent, because it cannot be encrypted: {code} {}", clean(who));
        }
        Notice::NoAccount { nick } => eprintln!("! {} has no account to encrypt for.", clean(nick)),
        Notice::DeviceWaits => eprintln!("* Another device of this account waits to be approved."),
        Notice::BanCannotEnd => {
            eprintln!("! Nothing was done: bans cannot end by themselves on this server.");
        }
        Notice::SomebodyElse { nick } => eprintln!("! Somebody else is called {} now.", clean(nick)),
        Notice::Ignored { nick, on: true } => eprintln!("* {} is ignored now", clean(nick)),
        Notice::Ignored { nick, on: false } => eprintln!("* {} is not ignored any more", clean(nick)),
        Notice::Bot { code, channel, nick, text, .. } => {
            eprintln!("* Bot {nick} in {channel}: {code} {text}")
        }
        Notice::CallEnded { peer, reason } => eprintln!("* The call with {} is over: {reason}", clean(peer)),
        Notice::Call { code } => eprintln!("* Call: {code}"),
        Notice::Show { what: "help", .. } => {
            for (name, usage) in input::COMMANDS {
                eprintln!("  /{name} {usage}");
            }
        }
        Notice::Show { what: "channels", .. } => eprintln!("! Use /raw LIST here."),
        Notice::Show { .. } => eprintln!("! This is only possible in the app."),
    }
}

fn answer_lines(answer: &Answer) {
    match answer {
        Answer::Person(person) if !person.found => eprintln!("* {} is not there", person.nick),
        Answer::Person(person) => {
            eprintln!("* {} is {}@{} ({})", person.nick, person.user, person.host, person.realname);
            if let Some(account) = &person.account {
                eprintln!("  account {account}");
            }
            if let Some(reason) = &person.away {
                eprintln!("  away: {reason}");
            }
            if !person.channels.is_empty() {
                eprintln!("  in {}", person.channels.join(" "));
            }
            for (key, value) in &person.profile {
                eprintln!("  {key}: {value}");
            }
        }
        Answer::Bans { channel, bans } if !bans.is_empty() => {
            eprintln!("* Bans in {channel}:");
            for ban in bans {
                eprintln!("  {}{}", ban.who, if ban.mute { " (muted)" } else { "" });
            }
        }
        _ => {}
    }
}

fn describe(problem: &Problem) -> String {
    match problem {
        Problem::HostNotFound => "The host was not found.".into(),
        Problem::Unreachable(text) => format!("The server cannot be reached: {text}"),
        Problem::Timeout => "The server does not answer.".into(),
        Problem::Certificate { reason, fingerprint } => {
            let mut text = format!(
                "The certificate could not be confirmed: {reason}\nNothing was sent, and no password either."
            );
            if let Some(fingerprint) = fingerprint {
                text += &format!(
                    "\nIts SHA-256 fingerprint is\n  {fingerprint}\nIf the operator of the server names the \
                     same one, use it with --pin."
                );
            }
            text
        }
        Problem::Tls(text) => format!("TLS is not possible: {text}"),
        Problem::Proxy(text) => format!("The proxy does not work: {text}"),
        Problem::NeedsProxy => "This address can only be reached through Tor. Use --tor.".into(),
        Problem::PasswordMissing => "FERRIX_PASSWORD is not set.".into(),
        Problem::CertificateMissing => "This login needs a certificate. Use --cert.".into(),
        Problem::PlaintextForbidden => "Connections without TLS are not allowed.".into(),
        Problem::Settings(text) => text.clone(),
        Problem::LoginRefused(text) => format!("The login was refused: {text}"),
        Problem::LoginImpossible(text) => format!("The login is not possible: {text}"),
        Problem::AccountRequired => "This server needs an account.".into(),
        Problem::Refused(text) => format!("The server refuses the connection: {text}"),
        Problem::Lost(text) => format!("The connection was lost: {text}"),
    }
}
