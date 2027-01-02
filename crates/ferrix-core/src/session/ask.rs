//! Requests whose answers belong to whoever asked, and not into a
//! conversation (`labeled-response`).

use ferrix_irc::{Message, format, time};

use super::{Notice, Phase, Session};
use crate::answer::{Answer, Outcome};
use crate::batch::Item;
use crate::passkey;

/// The batch of one connection in an answer to `WHOIS`.
pub(super) const WHOIS_SESSION: &str = "obby.world/whois-session";

/// What an answer is for.
#[derive(Debug, Clone)]
pub(super) enum Asked {
    Modes(String),
    NamedModes(String),
    Bans(String),
    Bots(String),
    /// The address of somebody to keep out.
    BanWhom(super::channel::BanPlan),
    /// The address of somebody to let in again.
    UnbanWhom(super::channel::BanPlan),
    /// The list with the entries to take away.
    UnbanFrom(super::channel::BanPlan, Vec<String>),
    /// Who of a channel is away.
    Presence(String),
    /// Whether a channel takes nothing but encrypted messages.
    Secrecy(String),
    /// The account behind the nickname of a direct conversation.
    Account(String),
    /// The request with this number is from the worker for encryption.
    Keys(u64),
    Person(String),
    Passkeys,
    Certificates,
    /// What to sign for a new passkey with this name.
    PasskeyChallenge {
        name: String,
        pin: ferrix_auth::Secret,
        own: bool,
    },
    /// A login token in place of this one.
    LoginToken(ferrix_auth::Secret),
    Devices,
    Email,
    Search(String),
    /// The answer says nothing that counts.
    Nothing,
    Staff(super::staff::StaffAsked),
    /// How many channels there are, before they are listed.
    ChannelCount(String),
    Channels {
        text: String,
        large: bool,
    },
    Profile {
        key: String,
        value: Option<String>,
    },
    /// Something to change in the account.
    ChangeAccount {
        what: &'static str,
        command: &'static str,
        /// What the password is afterwards.
        password: Option<ferrix_auth::Secret>,
    },
}

/// Puts the lines of an answer one after the other. Those about one of
/// several connections say about which.
pub(super) fn lines(item: Item, out: &mut Vec<Message>) {
    match item {
        Item::Message(message) => out.push(message),
        Item::Batch(batch) if batch.kind == "draft/multiline" => out.extend(batch.into_multiline()),
        Item::Batch(batch) => {
            let from = out.len();
            for item in batch.items {
                lines(item, out);
            }
            if batch.kind == WHOIS_SESSION {
                let number = batch.params.first().cloned().unwrap_or_default();
                let here = batch.opening.tag("ferrix.chat/this-connection").is_some();
                for message in &mut out[from..] {
                    message.tags.push((WHOIS_SESSION.to_owned(), number.clone()));
                    if here {
                        message.tags.push(("ferrix.chat/this-connection".to_owned(), String::new()));
                    }
                }
            }
        }
    }
}

impl Session {
    /// Whether the server says which answer belongs to which request.
    pub(super) fn can_ask(&self) -> bool {
        self.phase == Phase::Online && self.link.caps.has("labeled-response")
    }

    /// Sends a request and remembers what its answer is for. Says whether it
    /// was sent.
    pub(super) fn ask(&mut self, asked: Asked, message: Message) -> bool {
        let Some(message) = self.label(asked, message) else { return false };
        self.send(&message);
        true
    }

    /// The request with a label, if its answer can be told from others.
    pub(super) fn label(&mut self, asked: Asked, message: Message) -> Option<Message> {
        if !self.can_ask() {
            return None;
        }
        self.link.labels += 1;
        let label = format!("q{}", self.link.labels);
        let message = message.with_tag("label", label.clone());
        if message.to_line().is_err() {
            return None;
        }
        self.link.asked.insert(label, asked);
        Some(message)
    }

    pub(super) fn answer(&mut self, answer: Answer) {
        self.changes.answers.push(answer);
    }

    pub(super) fn answered(&mut self, asked: Asked, answer: &[Message]) {
        let find = |command: &str| answer.iter().find(|m| m.command == command);
        match asked {
            Asked::Modes(key) => self.on_modes(&key, answer),
            Asked::NamedModes(key) => self.on_named_modes(&key, answer),
            Asked::Bans(key) => {
                if let Some(channel) = self.buffers.get(&key).map(|b| b.name.clone()) {
                    self.answer(Answer::Bans { channel, bans: super::channel::read_bans(answer) });
                }
            }
            Asked::Bots(key) => {
                if let Some(channel) = self.buffers.get(&key).map(|b| b.name.clone()) {
                    self.answer(Answer::Bots { channel, bots: super::channel::read_bots(answer) });
                }
            }
            Asked::BanWhom(plan) => self.ban_known(&plan, answer),
            Asked::UnbanWhom(plan) => self.unban_known(plan, answer),
            Asked::UnbanFrom(plan, masks) => self.unban_listed(&plan, &masks, answer),
            Asked::Presence(key) => self.on_presence(&key, answer),
            Asked::Secrecy(key) => self.on_secrecy(&key, answer),
            Asked::Account(key) => self.on_account_of(&key, answer),
            Asked::Keys(id) => self.on_keys_answer(id, answer),
            Asked::Person(nick) => self.on_person(&nick, answer),
            Asked::Passkeys => self.on_passkeys(answer),
            Asked::Certificates => {
                let of = |kind| {
                    answer
                        .iter()
                        .filter(move |m| m.command == "NOTE" && m.param(0) == "ACCOUNT" && m.param(1) == kind)
                };
                // Without the end, the list may be cut short.
                let whole = of("CERT_END").next().is_some();
                let certificates = whole.then(|| of("CERT").map(|m| format::clean(m.last())).collect());
                self.answer(Answer::Certificates { certificates });
            }
            Asked::PasskeyChallenge { name, pin, own } => self.on_passkey_challenge(name, pin, own, answer),
            Asked::LoginToken(old) => self.on_login_token(&old, answer),
            Asked::Devices => {
                self.answer(Answer::Devices { devices: super::person::devices(answer, time::now()) })
            }
            Asked::Email => {
                let info = answer
                    .iter()
                    .find(|m| m.command == "NOTE" && m.param(1) == "INFO" && m.param(3) == "email");
                let address = info.map(|m| m.param(4)).filter(|a| !matches!(*a, "" | "-"));
                self.answer(Answer::Email { address: address.map(format::clean) });
            }
            Asked::Search(text) => self.on_found(text, answer),
            Asked::Nothing => {}
            Asked::Staff(asked) => self.staff_answered(asked, answer),
            Asked::ChannelCount(text) => {
                let count = find("254").and_then(|m| m.param(1).parse::<usize>().ok()).unwrap_or(0);
                self.list_channels(text, count > super::channel::LIST_MAX);
            }
            Asked::Channels { text, large } => self.on_channels(text, large, answer),
            Asked::Profile { key, value } => self.on_profile_saved(&key, value.as_deref(), answer),
            Asked::ChangeAccount { what, command, password } => {
                let outcome = outcome(command, answer);
                if let Outcome::Done { .. } = outcome {
                    match what {
                        "password" => self.changes.password = password,
                        "delete" => {
                            self.changes.account_deleted = true;
                            self.changes.lost_passkeys =
                                self.link.passkeys.iter().filter_map(|id| passkey::decode(id)).collect();
                        }
                        // These also end the login token of this device.
                        "logins" => self.renew_login(),
                        "passkey-removed" => {
                            self.changes.lost_passkeys.extend(self.link.leaving_passkey.take());
                            self.renew_login();
                        }
                        _ => {}
                    }
                } else if what == "passkey-added"
                    && matches!(&outcome, Outcome::Refused { code, .. } if code != "NO_ANSWER")
                {
                    self.changes.lost_passkeys.extend(self.link.added_passkey.take());
                }
                self.answer(Answer::Done { what, outcome });
            }
        }
    }

    /// The connection is gone: what was asked for gets no answer any more.
    pub(super) fn forget_asked(&mut self) {
        for (_, asked) in std::mem::take(&mut self.link.asked) {
            let what = match asked {
                Asked::ChangeAccount { what, .. } => what,
                Asked::Keys(id) => {
                    self.changes.keys.push((id, None));
                    continue;
                }
                Asked::Profile { .. } => "profile",
                Asked::Staff(asked) => match asked.what() {
                    // The end of the connection is the answer.
                    Some("staff-stopped") if matches!(asked, super::staff::StaffAsked::Do(..)) => {
                        self.staff_done("staff-stopped", Outcome::Done { code: String::new() });
                        continue;
                    }
                    Some(what) => what,
                    None => continue,
                },
                Asked::PasskeyChallenge { .. } => "passkey-added",
                _ => continue,
            };
            let outcome = Outcome::Refused { code: "NO_ANSWER".into(), text: String::new() };
            self.answer(Answer::Done { what, outcome });
        }
        self.profile_saving = None;
    }

    /// Changes something in the account.
    pub(super) fn ask_account(
        &mut self,
        what: &'static str,
        message: Message,
        password: Option<ferrix_auth::Secret>,
    ) {
        let command = if message.command == "VERIFY" { "VERIFY" } else { "ACCOUNT" };
        let code = if self.phase != Phase::Online {
            "NO_ANSWER"
        } else if !self.ask(Asked::ChangeAccount { what, command, password }, message) {
            // A password with a space cannot stand in the middle of a line.
            "UNSENDABLE"
        } else {
            return;
        };
        let outcome = Outcome::Refused { code: code.into(), text: String::new() };
        self.answer(Answer::Done { what, outcome });
    }

    /// Says that something did not work, in words of the interface.
    pub(super) fn tell(&mut self, notice: Notice) {
        self.changes.notices.push(notice);
    }
}

/// What the server made of a request that changes an account.
pub(crate) fn outcome(command: &str, answer: &[Message]) -> Outcome {
    if let Some(fail) = answer.iter().find(|m| m.command == "FAIL" && m.param(0) == command) {
        return Outcome::Refused { code: fail.param(1).to_owned(), text: format::to_plain(fail.last()) };
    }
    // `REGISTER` and `VERIFY` answer with themselves.
    let own = answer.iter().find(|m| m.command == command && command != "ACCOUNT");
    let note = answer.iter().find(|m| m.command == "NOTE" && m.param(0) == command);
    match own.map(|m| m.param(0)).or(note.map(|m| m.param(1))) {
        Some(code) => Outcome::Done { code: code.to_owned() },
        None => {
            let error = answer.iter().find(|m| m.command.starts_with(['4', '5']) && m.command.len() == 3);
            let text = error.map(|m| format::to_plain(m.last())).unwrap_or_default();
            Outcome::Refused { code: "NO_ANSWER".into(), text }
        }
    }
}
