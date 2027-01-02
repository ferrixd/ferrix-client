//! What an operator of the server does: see [`crate::staff`].

use ferrix_irc::{Message, format, time};

use super::ask::Asked;
use super::{Phase, Session};
use crate::answer::{Answer, Outcome};
use crate::staff::{self, AccountChange, BanKind, Online, StaffAnswer, StaffQuestion, TOPICS};

/// After so long without a use, Ferrix gives the rights back.
const IDLE: i64 = 15 * 60 * 1000;
/// With more people than this, they are only listed for a text.
const MANY: u32 = 2000;
/// The most people that are shown at once.
const SHOWN: usize = 300;

/// What belongs to the rights on one connection.
#[derive(Debug, Default)]
pub(super) struct Staff {
    pub operator: bool,
    /// The name this person became an operator with, if Ferrix asked for it.
    name: Option<String>,
    /// When the rights were last used.
    pub used: i64,
    /// Whether the events are shown apart from other notices.
    watching: bool,
    people: u32,
}

/// What an answer for an operator is for.
#[derive(Debug, Clone)]
pub(super) enum StaffAsked {
    Counts,
    Uptime,
    Version,
    Servers,
    Users(String),
    Bans(BanKind),
    Preview(BanKind, String),
    Account(String),
    /// Something to do; the command it was asked with.
    Do(&'static str, &'static str),
    Enter(String),
    /// The password is right: now the server may end.
    Stop {
        restart: bool,
    },
}

impl StaffAsked {
    /// What to say was not done when no answer comes any more.
    pub(super) const fn what(&self) -> Option<&'static str> {
        match self {
            Self::Do(what, _) => Some(*what),
            Self::Enter(_) => Some("staff-entered"),
            Self::Stop { .. } => Some("staff-stopped"),
            _ => None,
        }
    }
}

impl Session {
    /// Whether this person is an operator of the server now.
    #[must_use]
    pub const fn is_staff(&self) -> bool {
        self.link.staff.operator
    }

    fn staff_answer(&mut self, answer: StaffAnswer) {
        self.answer(Answer::Staff(answer));
    }

    pub(super) fn staff_done(&mut self, what: &'static str, outcome: Outcome) {
        self.answer(Answer::Done { what, outcome });
    }

    /// Asks for something; what does not get out is refused at once.
    fn staff_ask(&mut self, asked: StaffAsked, message: Message) {
        let what = asked.what();
        if !self.ask(Asked::Staff(asked), message)
            && let Some(what) = what
        {
            let code = if self.phase == Phase::Online { "UNSENDABLE" } else { "NO_ANSWER" };
            self.staff_done(what, Outcome::Refused { code: code.into(), text: String::new() });
        }
    }

    fn staff_do<'a>(
        &mut self,
        what: &'static str,
        command: &'static str,
        params: impl IntoIterator<Item = &'a str>,
    ) {
        self.staff_ask(StaffAsked::Do(what, command), Message::new(command, params));
    }

    #[allow(clippy::too_many_lines)] // One arm for each question.
    pub(super) fn staff_question(&mut self, question: StaffQuestion) {
        if !matches!(question, StaffQuestion::Overview { .. }) {
            self.link.staff.used = time::now();
        }
        match question {
            StaffQuestion::Enter { name, password } => {
                if !self.link.protected {
                    let outcome = Outcome::Refused { code: "UNPROTECTED".into(), text: String::new() };
                    return self.staff_done("staff-entered", outcome);
                }
                let message = Message::new("OPER", [name.trim(), password.expose()]);
                self.staff_ask(StaffAsked::Enter(name.trim().to_owned()), message);
            }
            StaffQuestion::Leave => self.leave_staff(),
            StaffQuestion::Overview { all } => {
                let ask = |command: &str| Message::new(command, Vec::<String>::new());
                self.staff_ask(StaffAsked::Counts, ask("LUSERS"));
                self.staff_ask(StaffAsked::Uptime, Message::new("STATS", ["u"]));
                if all {
                    self.staff_ask(StaffAsked::Version, ask("VERSION"));
                    self.staff_ask(StaffAsked::Servers, ask("LINKS"));
                }
            }
            StaffQuestion::Users { text } => {
                let text = text.trim().to_owned();
                let large = self.link.staff.people > MANY;
                if large && text.is_empty() {
                    let total = self.link.staff.people as usize;
                    let answer = StaffAnswer::Users { text, users: Vec::new(), total, large };
                    return self.staff_answer(answer);
                }
                // A server with many people searches itself.
                let mask = if !large {
                    "*".to_owned()
                } else if text.contains(['*', '?']) {
                    text.clone()
                } else {
                    format!("*{text}*")
                };
                self.staff_ask(StaffAsked::Users(text), Self::who(&mask));
            }
            StaffQuestion::Kill { nick, reason } => {
                let reason = if reason.trim().is_empty() { "Killed" } else { reason.trim() };
                // Several at once would hide which of them it did not find.
                let nick = nick.split(',').next().unwrap_or_default();
                self.staff_do("staff-killed", "KILL", [nick, reason]);
            }
            StaffQuestion::Host { nick, host } => {
                self.staff_do("staff-host", "CHGHOST", [nick.as_str(), host.trim()]);
            }
            StaffQuestion::Bans => {
                for kind in BanKind::ALL {
                    self.staff_ask(StaffAsked::Bans(kind), Message::new("STATS", [kind.letter()]));
                }
            }
            StaffQuestion::Preview { kind, mask } => {
                if self.link.staff.people > MANY {
                    return self.staff_answer(StaffAnswer::Preview { kind, mask, hits: None });
                }
                self.staff_ask(StaffAsked::Preview(kind, mask), Self::who("*"));
            }
            StaffQuestion::Ban { kind, mask, reason, minutes, force } => {
                let mut params: Vec<String> = Vec::new();
                if force {
                    params.push("-force".into());
                }
                params.extend(minutes.filter(|m| *m > 0).map(|m| m.to_string()));
                params.push(mask.trim().to_owned());
                if !reason.trim().is_empty() {
                    params.push(reason.trim().to_owned());
                }
                self.staff_do("staff-banned", kind.command(), params.iter().map(String::as_str));
            }
            StaffQuestion::Lift { kind, mask } => {
                let command = match kind {
                    BanKind::Kline => "UNKLINE",
                    BanKind::Gline => "UNGLINE",
                    BanKind::Dline => "UNDLINE",
                };
                self.staff_do("staff-lifted", command, [mask.as_str()]);
            }
            StaffQuestion::Account { name } => {
                let name = name.trim().to_owned();
                let message = Message::new("ACCOUNT", ["INFO", &name]);
                self.staff_ask(StaffAsked::Account(name), message);
            }
            StaffQuestion::ChangeAccount { name, change } => {
                let (what, rest): (_, Vec<&str>) = match &change {
                    AccountChange::Password { new } => ("staff-password", vec!["PASSWORD", new.expose()]),
                    AccountChange::Email { address } => {
                        let address = address.trim();
                        ("staff-email", vec!["EMAIL", if address.is_empty() { "*" } else { address }])
                    }
                    AccountChange::Confirm => ("staff-confirmed", vec!["VERIFY"]),
                    AccountChange::RemoveCertificate { fingerprint } => {
                        ("staff-certificate", vec!["CERT", "DEL", fingerprint])
                    }
                    AccountChange::Delete => ("staff-deleted", vec!["DROP"]),
                };
                self.staff_do(what, "ACCOUNT", ["SET", &name].into_iter().chain(rest));
            }
            StaffQuestion::TakeChannel { channel } => {
                let key = self.fold(&channel);
                // Without a label: this joins a channel like any other way.
                if self.buffers.get(&key).is_some_and(|b| b.joined) {
                    self.changes.show = Some(key);
                } else {
                    self.show_when_joined(&key);
                    self.send(&Message::new("SAJOIN", [channel.as_str()]));
                }
                let nick = self.nick.clone();
                self.send(&Message::new("SAMODE", [channel.as_str(), "+o", &nick]));
            }
            StaffQuestion::Announce { text } => {
                // One line is one announcement.
                let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
                self.staff_do("staff-announced", "WALLOPS", [text.as_str()]);
            }
            StaffQuestion::Rehash => self.staff_do("staff-rehashed", "REHASH", []),
            StaffQuestion::Connect { server } => {
                self.staff_do("staff-connected", "CONNECT", [server.trim()]);
            }
            StaffQuestion::Disconnect { server } => {
                self.staff_do("staff-disconnected", "SQUIT", [server.as_str()]);
            }
            StaffQuestion::Stop { restart, password } => {
                let Some(name) = self.link.staff.name.clone().filter(|_| self.link.protected) else {
                    let outcome = Outcome::Refused { code: "ENTER_FIRST".into(), text: String::new() };
                    return self.staff_done("staff-stopped", outcome);
                };
                let message = Message::new("OPER", [name.as_str(), password.expose()]);
                self.staff_ask(StaffAsked::Stop { restart }, message);
            }
            StaffQuestion::Watch { topics } => {
                let topics: Vec<&str> =
                    TOPICS.iter().copied().filter(|topic| topics.iter().any(|t| t == topic)).collect();
                self.link.staff.watching = true;
                let (nick, topics) = (self.nick.clone(), topics.join(","));
                let params = if topics.is_empty() {
                    vec![nick.as_str(), "-s"]
                } else {
                    vec![nick.as_str(), "+s", &topics]
                };
                self.staff_do("staff-watched", "MODE", params);
            }
        }
    }

    fn who(mask: &str) -> Message {
        Message::new("WHO", [mask, staff::WHO_FIELDS])
    }

    fn leave_staff(&mut self) {
        let nick = self.nick.clone();
        self.send(&Message::new("MODE", [nick.as_str(), "-o"]));
    }

    pub(super) fn staff_answered(&mut self, asked: StaffAsked, answer: &[Message]) {
        // What others also see, and the events, are no part of the answer.
        let ours = |m: &&Message| match m.command.as_str() {
            "FAIL" | "NOTE" | "ACK" => false,
            "NOTICE" => is_event(m),
            command => !command.starts_with(|c: char| c.is_ascii_digit()),
        };
        for message in answer.iter().filter(ours) {
            self.message(message, None);
        }
        match asked {
            StaffAsked::Counts => {
                let counts = staff::read_counts(answer);
                self.link.staff.people = counts.users.unwrap_or(0);
                self.staff_answer(StaffAnswer::Counts(counts));
            }
            StaffAsked::Uptime => {
                let line = answer.iter().find(|m| m.command == "242");
                if let Some(seconds) = line.and_then(|m| staff::read_uptime(m.last())) {
                    self.staff_answer(StaffAnswer::Uptime { seconds });
                }
            }
            StaffAsked::Version => {
                if let Some(line) = answer.iter().find(|m| m.command == "351") {
                    let version = format::clean(line.param(1));
                    self.staff_answer(StaffAnswer::Version { version });
                }
            }
            StaffAsked::Servers => {
                self.staff_answer(StaffAnswer::Servers { servers: staff::read_servers(answer) });
            }
            StaffAsked::Users(text) => {
                let large = self.link.staff.people > MANY;
                let words: Vec<String> = text.to_lowercase().split_whitespace().map(str::to_owned).collect();
                let mut users = staff::read_users(answer);
                if !large {
                    users.retain(|user| words.iter().all(|word| has(user, word)));
                }
                let total = users.len();
                users.truncate(SHOWN);
                self.staff_answer(StaffAnswer::Users { text, users, total, large });
            }
            StaffAsked::Bans(kind) => {
                self.staff_answer(StaffAnswer::Bans { kind, bans: staff::read_bans(answer) });
            }
            StaffAsked::Preview(kind, mask) => {
                let users = staff::read_users(answer).into_iter();
                let hits = users.filter(|user| staff::hits(kind, mask.trim(), user)).map(|user| user.nick);
                let hits = Some(hits.collect());
                self.staff_answer(StaffAnswer::Preview { kind, mask, hits });
            }
            StaffAsked::Account(name) => {
                self.staff_answer(StaffAnswer::Account(staff::read_account(&name, answer)));
            }
            StaffAsked::Do(what, command) => self.staff_done(what, judge(command, answer)),
            StaffAsked::Enter(name) => {
                let outcome = entered(answer);
                if matches!(outcome, Outcome::Done { .. }) {
                    self.set_staff(true);
                    self.link.staff.name = Some(name);
                    self.link.staff.used = time::now();
                }
                self.staff_done("staff-entered", outcome);
            }
            StaffAsked::Stop { restart } => match entered(answer) {
                Outcome::Done { .. } => {
                    let command = if restart { "RESTART" } else { "DIE" };
                    self.staff_do("staff-stopped", command, []);
                }
                refused @ Outcome::Refused { .. } => self.staff_done("staff-stopped", refused),
            },
        }
    }

    pub(super) fn set_staff(&mut self, on: bool) {
        if self.link.staff.operator != on {
            self.link.staff.operator = on;
            self.changes.network = true;
        }
        if !on {
            // The server forgets the events at the same time.
            self.link.staff.name = None;
            self.link.staff.watching = false;
        }
    }

    /// The modes of this person have changed.
    pub(super) fn on_own_modes(&mut self, modes: &str) {
        let mut on = true;
        for mode in modes.chars() {
            match mode {
                '+' => on = true,
                '-' => on = false,
                'o' => self.set_staff(on),
                _ => {}
            }
        }
    }

    /// A notice of the server about what happened there. Says whether it was
    /// one: those can hold addresses of people, and do not go into the history.
    pub(super) fn on_staff_event(&mut self, text: &str, at: i64) -> bool {
        if !self.link.staff.watching {
            return false;
        }
        let Some((topic, text)) = text.strip_prefix("*** ").and_then(|text| text.split_once(": ")) else {
            return false;
        };
        if !TOPICS.contains(&topic) {
            return false;
        }
        let text = format::to_plain(text);
        self.staff_answer(StaffAnswer::Event { topic: topic.to_owned(), text, at });
        true
    }

    /// Gives the rights back when nobody used them for a while. Who became an
    /// operator with a command of their own keeps them.
    pub(super) fn staff_tick(&mut self, now: i64) {
        let staff = &self.link.staff;
        if staff.operator && staff.name.is_some() && now - staff.used > IDLE {
            // Once is enough, also if the server takes its time.
            self.link.staff.used = now;
            self.leave_staff();
            self.staff_answer(StaffAnswer::Idle);
        }
    }
}

fn has(user: &Online, word: &str) -> bool {
    let address = user.address.as_deref().unwrap_or_default();
    let account = user.account.as_deref().unwrap_or_default();
    [&user.nick, &user.user, &user.host, address, &user.server, account, &user.realname]
        .iter()
        .any(|text| text.to_lowercase().contains(word))
}

/// Server notices begin like this.
fn is_event(message: &Message) -> bool {
    message.last().starts_with("*** ")
}

/// Whether `OPER` worked.
fn entered(answer: &[Message]) -> Outcome {
    if answer.iter().any(|m| m.command == "381") {
        return Outcome::Done { code: String::new() };
    }
    judge_failed("OPER", answer)
        .unwrap_or_else(|| Outcome::Refused { code: "NO_ANSWER".into(), text: String::new() })
}

/// The error in an answer, if there is one.
fn judge_failed(command: &str, answer: &[Message]) -> Option<Outcome> {
    let refused = |code: &str, text: &str| {
        Some(Outcome::Refused { code: code.to_owned(), text: format::to_plain(text) })
    };
    for m in answer {
        match m.command.as_str() {
            "FAIL" if m.param(0) == command => return refused(m.param(1), m.last()),
            "723" => return refused("NO_PRIVILEGE", m.param(1)),
            code if code.len() == 3 && code.starts_with(['4', '5']) => return refused(code, m.last()),
            _ => {}
        }
    }
    None
}

/// Whether the server did what it was asked to. It says most of this in
/// notices for people, so those that mean no are known by their words.
fn judge(command: &str, answer: &[Message]) -> Outcome {
    if let Some(failed) = judge_failed(command, answer) {
        return failed;
    }
    for notice in answer.iter().filter(|m| m.command == "NOTICE" && !is_event(m)) {
        let text = notice.last();
        let code = if text.contains("-force") {
            "TOO_WIDE"
        } else if text.contains(" refused: ") || text.contains(" failed: ") {
            "REFUSED"
        } else if text.starts_with("No such ") || text.starts_with("CONNECT: ") {
            "NOT_FOUND"
        } else {
            continue;
        };
        return Outcome::Refused { code: code.into(), text: format::to_plain(text) };
    }
    Outcome::Done { code: String::new() }
}
