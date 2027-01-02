//! From the first line to the end of the registration.

use ferrix_auth::Exchange;
use ferrix_irc::Message;

use super::{BufferKind, Link, Phase, Session};
use crate::config::Problem;

/// How often another nickname is tried when one is taken.
const NICK_TRIES: u32 = 4;

impl Session {
    /// A connection is open. `protected` says whether it has TLS.
    pub fn connected(&mut self, protected: bool) {
        // The case mapping stays until the server names it again: the keys of
        // the conversations were made with it.
        let isupport = std::mem::take(&mut self.link.isupport);
        self.link = Link { protected, isupport, ..Link::default() };
        self.nick.clone_from(&self.identity.nick);
        self.set_phase(Phase::Negotiating);
        self.send(&Message::new("CAP", ["LS", "302"]));
        self.send(&Message::new("NICK", [self.nick.clone()]));
        let user: String = self.nick.chars().filter(char::is_ascii_alphanumeric).take(10).collect();
        let user = if user.is_empty() { "ferrix".to_owned() } else { user };
        let realname = match self.identity.realname.trim() {
            "" => self.nick.clone(),
            name => name.to_owned(),
        };
        self.send(&Message::new("USER", [user, "0".into(), "*".into(), realname]));
    }

    pub(super) fn on_cap(&mut self, message: &Message) {
        let list = message.last().to_owned();
        match message.param(1).to_ascii_uppercase().as_str() {
            "LS" => {
                self.link.caps.offer(&list);
                if message.param(2) != "*" {
                    self.on_sts();
                    self.request_caps();
                }
            }
            "NEW" => {
                self.link.caps.offer(&list);
                self.request_caps();
            }
            "DEL" => self.link.caps.withdraw(&list),
            "ACK" => {
                self.link.caps.acknowledge(&list);
                self.request_answered();
            }
            "NAK" => {
                // One unknown name refuses the whole list: ask one by one.
                let names: Vec<_> = list.split_whitespace().map(str::to_owned).collect();
                if names.len() > 1 {
                    for name in names {
                        self.link.requests += 1;
                        self.send(&Message::new("CAP", ["REQ", name.as_str()]));
                    }
                }
                self.request_answered();
            }
            _ => {}
        }
        self.check_calls();
        self.sync_push();
        self.changes.network = true;
    }

    fn on_sts(&mut self) {
        let caps = &self.link.caps;
        if self.link.protected {
            let duration = caps.number("sts", "duration").and_then(|n| u64::try_from(n).ok());
            self.changes.sts_duration = duration;
        } else if let Some(port) = caps.number("sts", "port").and_then(|n| u16::try_from(n).ok()) {
            self.changes.upgrade = Some(port);
        }
    }

    fn request_caps(&mut self) {
        // After an upgrade was found nothing more may be sent here.
        if self.changes.upgrade.is_some() {
            return;
        }
        let mut wanted = self.link.caps.wanted();
        if self.identity.credentials.is_none() {
            wanted.retain(|name| *name != "sasl");
        }
        // Then the server can tell a caller at once.
        if !self.options.calls {
            wanted.retain(|name| *name != super::calls::CAP);
        }
        let mut lines: Vec<String> = Vec::new();
        for name in wanted {
            match lines.last_mut() {
                Some(line) if line.len() + name.len() < 400 => {
                    line.push(' ');
                    line.push_str(name);
                }
                _ => lines.push(name.to_owned()),
            }
        }
        self.link.requests += lines.len();
        for line in &lines {
            self.send(&Message::new("CAP", ["REQ", line.as_str()]));
        }
        if lines.is_empty() {
            self.negotiated();
        }
    }

    fn request_answered(&mut self) {
        self.link.requests = self.link.requests.saturating_sub(1);
        if self.link.requests == 0 {
            self.negotiated();
        }
    }

    fn negotiated(&mut self) {
        if self.link.negotiated || self.phase == Phase::Online {
            return;
        }
        self.link.negotiated = true;
        let Some(credentials) = self.identity.credentials.clone() else {
            self.end_negotiation();
            return;
        };
        if !self.link.caps.has("sasl") {
            self.fail(Problem::LoginImpossible("the server has no SASL".to_owned()));
            return;
        }
        let offered = self.link.caps.value("sasl").unwrap_or("").to_owned();
        match Exchange::start(credentials, &offered, self.link.protected) {
            Ok(exchange) => {
                self.set_phase(Phase::Authenticating);
                self.send(&Message::new("AUTHENTICATE", [exchange.mechanism()]));
                self.link.exchange = Some(exchange);
            }
            Err(error) => self.fail(Problem::LoginImpossible(error.to_string())),
        }
    }

    fn end_negotiation(&mut self) {
        self.set_phase(Phase::Registering);
        if let Some(away) = self.away.clone().filter(|_| self.link.caps.has("draft/pre-away")) {
            self.send(&Message::new("AWAY", [away]));
        }
        self.send(&Message::new("CAP", ["END"]));
    }

    pub(super) fn on_authenticate(&mut self, message: &Message) {
        let Some(exchange) = &mut self.link.exchange else { return };
        match exchange.answer(message.param(0)) {
            Ok(parts) => {
                for part in parts {
                    self.send(&Message::new("AUTHENTICATE", [part]));
                }
            }
            Err(error) => {
                self.link.exchange = None;
                self.send(&Message::new("AUTHENTICATE", ["*"]));
                self.fail(Problem::LoginRefused(error.to_string()));
            }
        }
    }

    pub(super) fn on_login_result(&mut self, success: bool, message: &Message) {
        let Some(exchange) = self.link.exchange.take() else { return };
        if success && exchange.may_succeed() {
            self.link.logged_in = true;
            self.end_negotiation();
        } else if success {
            // The server skipped the step in which it proves itself.
            self.fail(Problem::LoginRefused(ferrix_auth::ScramError::ServerNotAuthentic.to_string()));
        } else {
            self.fail(Problem::LoginRefused(message.last().to_owned()));
        }
    }

    pub(super) fn on_nick_refused(&mut self, message: &Message) {
        if self.phase == Phase::Online {
            self.refused(message);
            return;
        }
        self.link.nick_tries += 1;
        if self.link.nick_tries >= NICK_TRIES || message.command == "432" {
            self.fail(Problem::Refused(message.last().to_owned()));
            return;
        }
        self.nick.push('_');
        self.send(&Message::new("NICK", [self.nick.clone()]));
    }

    pub(super) fn on_welcome(&mut self, message: &Message) {
        // A server that ignores CAP lets everybody in as a guest. Somebody who
        // set up a login must not appear without it.
        if self.identity.credentials.is_some() && !self.link.logged_in {
            self.fail(Problem::LoginImpossible("the server did not ask for the login".to_owned()));
            return;
        }
        message.param(0).clone_into(&mut self.nick);
    }

    /// The end of the message of the day: everything is known now.
    pub(super) fn on_ready(&mut self) {
        if self.phase == Phase::Online {
            return;
        }
        self.set_phase(Phase::Online);
        self.rekey();
        self.check_secrets();
        self.check_calls();
        let channels = self.buffers.values().filter(|buffer| buffer.kind == BufferKind::Channel);
        let (locked, open): (Vec<_>, Vec<_>) = channels
            .map(|buffer| (buffer.name.clone(), buffer.channel_key.clone()))
            .partition(|(_, key)| key.is_some());
        let open: Vec<String> = open.into_iter().map(|(name, _)| name).collect();
        for names in join_lines(&open) {
            self.send(&Message::new("JOIN", [names]));
        }
        for (name, key) in locked {
            self.send(&Message::new("JOIN", std::iter::once(name).chain(key)));
        }
        let direct = self.buffers.values().filter(|buffer| buffer.kind == BufferKind::Direct);
        let direct: Vec<String> = direct.map(|buffer| buffer.name.clone()).collect();
        self.monitor('+', &direct);
        for name in &direct {
            self.send_queued(&self.fold(name));
        }
        self.start_profiles();
        self.sync_push();
        self.sync_silence();
        if let Some(away) = self.away.clone().filter(|_| !self.link.caps.has("draft/pre-away")) {
            self.send(&Message::new("AWAY", [away]));
        }
        // Announcements of the operators reach only those who want them.
        self.send(&Message::new("MODE", [self.nick.clone(), "+w".into()]));
        self.catch_up_direct();
        self.renew_login_once();
    }

    /// Makes the keys anew, when the server compares names in another way than
    /// before.
    fn rekey(&mut self) {
        for (old, buffer) in std::mem::take(&mut self.buffers) {
            let key = self.fold(&buffer.name);
            let kind = self.kind_of(&buffer.name);
            if key != old {
                self.changes.buffers = true;
                let name = buffer.name.clone();
                self.changes.store.push(super::StoreOp::Rename { from: old, to: key.clone(), name });
            }
            self.buffers.insert(key, super::Buffer { kind, ..buffer });
        }
    }
}

/// Puts channels together into lines that are not too long.
fn join_lines(channels: &[String]) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for name in channels {
        match lines.last_mut() {
            Some(line) if line.len() + name.len() < 400 => {
                line.push(',');
                line.push_str(name);
            }
            _ => lines.push(name.clone()),
        }
    }
    lines
}
