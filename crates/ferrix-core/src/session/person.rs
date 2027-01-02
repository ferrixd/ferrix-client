//! Who the others are: profiles, who is away, who is ignored.

use std::collections::BTreeMap;
use std::sync::Arc;

use ferrix_irc::{Message, format};
use ferrix_storage::{ChatMessage, MessageKind};

use super::ask::{Asked, WHOIS_SESSION};
use super::{BufferKind, Notice, Phase, Session, StoreOp};
use crate::answer::{Answer, Device, Outcome, Person, Question};
use crate::passkey;
use crate::people::{PROFILE_KEYS, Profile, set_field};

/// Larger channels are not asked about as a whole.
const WHO_MAX: usize = 2000;
/// Token, channel, nickname, flags and account.
const WHO_FIELDS: &str = "%tcnfa,913";

/// The most profiles that are kept.
const MAX_PROFILES: usize = 20_000;

impl Session {
    /// Answers a question about the network, or changes something there.
    pub fn question(&mut self, question: Question) {
        let account = |params: &[&str]| Message::new("ACCOUNT", params.iter().copied());
        match question {
            Question::Person { nick } => {
                if !self.ask(Asked::Person(nick.clone()), Message::new("WHOIS", [nick.clone()])) {
                    self.on_person(&nick, &[]);
                }
            }
            Question::Channels { text } => self.find_channels(text),
            Question::Ignore { nick, account, on } => self.ignore(&nick, account, on),
            Question::Ignored => self.tell_ignored(),
            Question::Profile { fields } => self.save_profile(fields),
            Question::Away { reason } => self.set_away(reason.as_deref().unwrap_or("")),
            Question::Keys(question) => self.key_question(question),
            Question::Staff(question) => self.staff_question(question),
            Question::Encrypt { conversation, on } => self.turn(&conversation, on),
            Question::AcceptStranger { conversation } => self.accept_stranger(&conversation),
            Question::Devices => {
                let nick = self.nick.clone();
                if self.link.caps.has("obby.world/whois") {
                    self.ask(Asked::Devices, Message::new("WHOIS", [nick]));
                } else {
                    self.answer(Answer::Devices { devices: Vec::new() });
                }
            }
            Question::Email => {
                self.ask(Asked::Email, account(&["INFO"]));
            }
            Question::ChangeEmail { address } => {
                let address = if address.trim().is_empty() { "*" } else { address.trim() };
                self.ask_account("email", account(&["EMAIL", address]), None);
            }
            Question::VerifyEmail { code } => {
                let name = self.account.clone().unwrap_or_default();
                self.ask_account("verify", Message::new("VERIFY", [name, code.trim().to_owned()]), None);
            }
            Question::ChangePassword { old, new } => {
                let message = account(&["PASSWORD", old.expose(), new.expose()]);
                self.ask_account("password", message, Some(new));
            }
            Question::EndLogins => {
                self.ask_account("logins", account(&["LOGINTOKEN", "REVOKE", "*"]), None);
                self.ask(Asked::Nothing, account(&["TOKEN", "REVOKE"]));
            }
            Question::Passkeys => {
                if !self.has_passkeys() || !self.ask(Asked::Passkeys, account(&["PASSKEY", "LIST"])) {
                    self.answer(Answer::Passkeys { passkeys: None });
                }
            }
            Question::AddPasskey { name, pin, own } => {
                let asked = Asked::PasskeyChallenge { name, pin, own };
                if !self.ask(asked, account(&["PASSKEY", "CHALLENGE"])) {
                    self.passkey_refused("NO_ANSWER", String::new());
                }
            }
            Question::RenamePasskey { id, name } => {
                self.ask_account("passkey-renamed", account(&["PASSKEY", "RENAME", &id, name.trim()]), None);
            }
            Question::RemovePasskey { id } => {
                self.ask_account("passkey-removed", account(&["PASSKEY", "DEL", &id]), None);
                self.link.leaving_passkey = passkey::decode(&id);
            }
            Question::Certificates => {
                let sasl = self.link.caps.value("sasl").unwrap_or_default();
                let offered = sasl.split(',').any(|name| name.eq_ignore_ascii_case("EXTERNAL"));
                if !offered || !self.ask(Asked::Certificates, account(&["CERT", "LIST"])) {
                    self.answer(Answer::Certificates { certificates: None });
                }
            }
            Question::AddCertificate { fingerprint } => {
                self.ask_account("certificate-added", account(&["CERT", "ADD", &fingerprint]), None);
            }
            Question::RemoveCertificate { fingerprint } => {
                self.ask_account("certificate-removed", account(&["CERT", "DEL", &fingerprint]), None);
            }
            Question::DeleteAccount { password } => {
                self.ask_account("delete", account(&["DROP", password.expose()]), None);
            }
        }
    }

    // --- profiles ---

    /// Whether the server has profiles.
    #[must_use]
    pub fn has_profiles(&self) -> bool {
        self.link.caps.has("draft/metadata-3") || self.link.caps.has("draft/metadata-2")
    }

    /// The profiles that are known, by folded nickname.
    #[must_use]
    pub const fn profiles(&self) -> &BTreeMap<String, Arc<Profile>> {
        &self.profiles
    }

    /// After the welcome: asks to be told about profiles.
    pub(super) fn start_profiles(&mut self) {
        self.profiles.clear();
        self.changes.profiles = true;
        if self.has_profiles() {
            let keys = PROFILE_KEYS.iter().map(|(key, _)| *key);
            self.send(&Message::new("METADATA", ["*", "SUB"].into_iter().chain(keys)));
            self.send(&Message::new("METADATA", ["*", "LIST"]));
        }
    }

    /// The server says what a field of a profile is.
    pub(super) fn on_metadata(&mut self, target: &str, key: &str, value: Option<&str>) {
        if target.is_empty() || self.link.isupport.is_channel(target) {
            return;
        }
        let folded = if target == "*" { self.fold(&self.nick) } else { self.fold(target) };
        if self.profiles.len() >= MAX_PROFILES && !self.profiles.contains_key(&folded) {
            return;
        }
        let profile = self.profiles.entry(folded.clone()).or_default();
        if set_field(Arc::make_mut(profile), key, value) {
            self.changes.profiles = true;
        }
        if self.profiles.get(&folded).is_some_and(|profile| profile.is_empty()) {
            self.profiles.remove(&folded);
        }
    }

    /// `774`: the values come when they are asked for, in so many seconds.
    pub(super) fn sync_later(&mut self, target: &str, seconds: i64, now: i64) {
        // Several of them, as after joining, become one request.
        let (at, targets) = self.link.sync.get_or_insert_with(|| (0, Default::default()));
        *at = (*at).max(now + (seconds.clamp(0, 600) * 1000).max(500));
        targets.insert(target.to_owned());
    }

    pub(super) fn sync_due(&mut self, now: i64) {
        if let Some((_, targets)) = self.link.sync.take_if(|(at, _)| *at <= now) {
            let target = match targets.first() {
                Some(only) if targets.len() == 1 => only.clone(),
                _ => "*ALL".to_owned(),
            };
            self.send(&Message::new("METADATA", [target, "SYNC".into()]));
        }
    }

    fn save_profile(&mut self, fields: Vec<(String, String)>) {
        let fields: Vec<_> = fields
            .into_iter()
            .filter(|(key, _)| PROFILE_KEYS.iter().any(|(known, _)| known == key))
            .collect();
        let mut waiting = 0;
        for (key, value) in fields {
            let value = Some(value.trim().to_owned()).filter(|value| !value.is_empty());
            let params = ["*", "SET", &key].into_iter().chain(value.as_deref());
            let message = Message::new("METADATA", params);
            if self.has_profiles() && self.ask(Asked::Profile { key, value }, message) {
                waiting += 1;
            }
        }
        if waiting == 0 {
            let outcome = Outcome::Refused { code: "NO_ANSWER".into(), text: String::new() };
            self.answer(Answer::Done { what: "profile", outcome });
        } else {
            self.profile_saving = Some((waiting, None));
        }
    }

    pub(super) fn on_profile_saved(&mut self, key: &str, value: Option<&str>, answer: &[Message]) {
        // Clearing what is empty already is no mistake.
        let fail =
            answer.iter().find(|m| m.command == "FAIL" && !(value.is_none() && m.param(1) == "KEY_NOT_SET"));
        let refused = fail.map(|m| (format!("{} {key}", m.param(1)), format::to_plain(m.last())));
        if refused.is_none() {
            self.on_metadata("*", key, value);
        }
        let Some((waiting, problem)) = &mut self.profile_saving else { return };
        *waiting -= 1;
        *problem = problem.take().or(refused);
        if *waiting == 0 {
            let problem = problem.take();
            self.profile_saving = None;
            let outcome = match problem {
                Some((code, text)) => Outcome::Refused { code, text },
                None => Outcome::Done { code: "SAVED".into() },
            };
            self.answer(Answer::Done { what: "profile", outcome });
        }
    }

    // --- away ---

    /// Says to everybody that the person is away; an empty reason means back.
    pub(super) fn set_away(&mut self, reason: &str) {
        self.away = Some(reason.to_owned()).filter(|reason| !reason.is_empty());
        self.changes.network = true;
        if self.phase == Phase::Online {
            self.send(&Message::new("AWAY", self.away.clone()));
        }
    }

    /// A conversation is shown: finds out who of its members is away. The
    /// server only reports changes.
    pub(super) fn look(&mut self, key: &str) {
        let Some(buffer) = self.buffers.get(key) else { return };
        let fits = buffer.kind == BufferKind::Channel
            && buffer.joined
            && (1..=WHO_MAX).contains(&buffer.members.len());
        let name = buffer.name.clone();
        if fits
            && self.can_ask()
            && self.link.isupport.get("WHOX").is_some()
            && self.link.looked.insert(key.to_owned())
        {
            self.ask(Asked::Presence(key.to_owned()), Message::new("WHO", [name, WHO_FIELDS.into()]));
        }
    }

    pub(super) fn on_presence(&mut self, key: &str, answer: &[Message]) {
        self.link.facts.accounts.insert(key.to_owned());
        for message in answer.iter().filter(|m| m.command == "354") {
            let (folded, flags) = (self.fold(message.param(3)), message.param(4));
            let account = Some(message.param(5)).filter(|a| !matches!(*a, "" | "0")).map(str::to_owned);
            if let Some(member) = self.buffers.get_mut(key).and_then(|b| b.members.get_mut(&folded)) {
                member.away = flags.starts_with('G');
                member.bot = flags.contains('B');
                member.oper = flags.contains('*');
                member.account = account;
                self.changes.members.insert(key.to_owned());
            }
        }
        self.pump(key);
    }

    // --- one person ---

    pub(super) fn on_person(&mut self, nick: &str, answer: &[Message]) {
        let mut person = read_person(answer);
        if person.nick.is_empty() {
            nick.clone_into(&mut person.nick);
        }
        if person.account.is_none() {
            person.account = self.account_of(&person.nick);
        }
        person.me = self.is_me(&person.nick);
        person.ignored = self.is_ignored(&person.nick, person.account.as_deref());
        if let Some(profile) = self.profiles.get(&self.fold(&person.nick)) {
            person.profile = Profile::clone(profile);
        } else if self.has_profiles() && person.found && !person.me {
            // Nobody in a common channel; the answer is asked for only once.
            let keys = PROFILE_KEYS.iter().map(|(key, _)| *key);
            let params = [person.nick.as_str(), "GET"].into_iter().chain(keys);
            self.send(&Message::new("METADATA", params));
        }
        self.answer(Answer::Person(Box::new(person)));
    }

    // --- who is ignored ---

    /// Whether what somebody sends is hidden.
    #[must_use]
    pub fn is_ignored(&self, nick: &str, account: Option<&str>) -> bool {
        !self.ignored.0.is_empty()
            && !self.is_me(nick)
            && self.ignored.has(self.link.isupport.casemapping(), nick, account)
    }

    pub(super) fn ignore(&mut self, nick: &str, account: Option<String>, on: bool) {
        if self.is_me(nick) {
            return;
        }
        let account = account.or_else(|| self.account_of(nick));
        let mapping = self.link.isupport.casemapping();
        if self.ignored.set(mapping, nick, account.as_deref(), on) {
            self.ignored_changed();
            self.tell(Notice::Ignored { nick: nick.to_owned(), on });
        }
        self.tell_ignored();
    }

    pub(super) fn ignored_changed(&mut self) {
        self.changes.store.push(StoreOp::Ignored { people: self.ignored.0.clone() });
        self.sync_silence();
        for key in self.buffers.keys().cloned().collect::<Vec<_>>() {
            self.recount(&key);
            self.changes.messages.insert(key);
        }
    }

    pub(super) fn tell_ignored(&mut self) {
        let mut people = self.ignored.0.clone();
        people.sort_by_key(|person| person.nick.to_lowercase());
        self.answer(Answer::Ignored { people });
    }

    /// Tells the server whose direct messages not to deliver. It forgets that
    /// with the connection.
    pub(super) fn sync_silence(&mut self) {
        let limit = self.link.isupport.get("SILENCE").and_then(|n| n.parse().ok()).unwrap_or(0_usize);
        if limit == 0 || self.phase != Phase::Online {
            return;
        }
        let people = self.ignored.0.iter().rev().take(limit);
        let wanted: std::collections::BTreeSet<String> = people.map(|p| format!("{}!*@*", p.nick)).collect();
        let before = std::mem::replace(&mut self.link.silenced, wanted.clone());
        for mask in before.difference(&wanted) {
            self.send(&Message::new("SILENCE", [format!("-{mask}")]));
        }
        for mask in wanted.difference(&before) {
            self.send(&Message::new("SILENCE", [format!("+{mask}")]));
        }
    }

    /// The messages to show: all but those of ignored people.
    #[must_use]
    pub fn visible(&self, key: &str) -> Vec<Arc<ChatMessage>> {
        let Some(buffer) = self.buffers.get(key) else { return Vec::new() };
        let shown = |m: &&Arc<ChatMessage>| m.own || !self.is_ignored(&m.nick, m.account.as_deref());
        buffer.messages.iter().filter(shown).cloned().collect()
    }

    /// The newest message of a conversation that somebody wrote, without
    /// those of ignored people.
    #[must_use]
    pub fn last(&self, key: &str) -> Option<Arc<ChatMessage>> {
        let written = |m: &&Arc<ChatMessage>| !matches!(m.kind, MessageKind::Event(_));
        let shown = |m: &&Arc<ChatMessage>| m.own || !self.is_ignored(&m.nick, m.account.as_deref());
        self.buffers.get(key)?.messages.iter().rev().filter(written).find(shown).cloned()
    }
}

fn read_person(answer: &[Message]) -> Person {
    let mut person = Person::default();
    let number = |message: &Message, at: usize| message.param(at).parse::<i64>().ok();
    for message in answer {
        let last = || format::to_plain(message.last());
        match message.command.as_str() {
            "311" => {
                person.found = true;
                person.nick = format::clean(message.param(1));
                person.user = format::clean(message.param(2));
                person.host = format::clean(message.param(3));
                person.realname = last();
            }
            "312" => person.server = format::clean(message.param(2)),
            "301" => person.away = Some(last()),
            "313" => person.operator = true,
            "335" => person.bot = true,
            "671" => person.secure = true,
            "330" => person.account = Some(format::clean(message.param(2))),
            "319" => person.channels.extend(last().split_whitespace().map(str::to_owned)),
            // With several connections, the one that is used.
            "317" => {
                let idle = number(message, 2);
                person.idle = person.idle.into_iter().chain(idle).min();
                let since = number(message, 3).map(|s| s.saturating_mul(1000));
                person.since = person.since.into_iter().chain(since).min();
            }
            // 760 is the profile, which comes on its own way as well.
            "760" | "318" | "378" | "276" | "338" | "401" | "307" | "FAIL" => {}
            _ => person.more.push(last()),
        }
    }
    person.more.dedup();
    person
}

/// The own connections, this one first.
pub(super) fn devices(answer: &[Message], now: i64) -> Vec<Device> {
    let mut devices: BTreeMap<&str, Device> = BTreeMap::new();
    for message in answer {
        let Some(number) = message.tag(WHOIS_SESSION) else { continue };
        let device = devices.entry(number).or_default();
        device.here |= message.tag("ferrix.chat/this-connection").is_some();
        match message.command.as_str() {
            "317" => {
                let number = |at: usize| message.param(at).parse::<i64>().unwrap_or(0);
                device.active = now.saturating_sub(number(2).saturating_mul(1000));
                device.since = number(3).saturating_mul(1000);
            }
            "671" => device.secure = true,
            // "is connecting from <user>@<host> <ip>"
            "378" => {
                let address = message.last().split_once('@').map_or("", |(_, rest)| rest);
                device.address = format::clean(address.split(' ').next().unwrap_or(""));
            }
            _ => {}
        }
    }
    let mut devices: Vec<_> = devices.into_values().collect();
    devices.sort_by_key(|device| (!device.here, std::cmp::Reverse(device.active)));
    devices
}
