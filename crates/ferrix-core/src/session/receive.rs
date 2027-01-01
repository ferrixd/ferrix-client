//! What the server sends.

use std::sync::Arc;

use ferrix_irc::isupport::ModeKind;
use ferrix_irc::{Message, format, time};
use ferrix_storage::{ChatMessage, Delivery, EventKind, MessageKind};

use super::{BufferKind, CatchUp, Member, Notice, Phase, SERVER, Session, StoreOp, selector};
use crate::batch::{Batch, Item};
use crate::config::Problem;

/// How many pages are loaded for a channel after a time away. What is older
/// stays on the server.
const CATCH_UP_PAGES: u32 = 10;

/// How far back direct messages are looked for on the first connection.
const DIRECT_DAYS: i64 = 7;

/// The longest reaction that is shown: one emoji can have many code points.
const MAX_REACTION: usize = 64;

impl Session {
    /// Takes one line of the server.
    pub fn receive(&mut self, line: &[u8]) {
        // A broken line is no reason to end the connection.
        let Ok(message) = Message::parse(line) else { return };
        if let Some(item) = self.link.batches.add(message) {
            self.item(item, None);
        }
    }

    fn item(&mut self, item: Item, label: Option<&str>) {
        match item {
            Item::Message(message) => {
                let own = message.tag("label").map(str::to_owned);
                self.message(&message, own.as_deref().or(label));
            }
            Item::Batch(batch) => self.batch(batch, label),
        }
    }

    fn batch(&mut self, batch: Batch, label: Option<&str>) {
        let own = batch.opening.tag("label").map(str::to_owned);
        let label = own.as_deref().or(label);
        match batch.kind.as_str() {
            "chathistory" => self.on_history(batch),
            "draft/chathistory-targets" => self.on_targets(&batch),
            "draft/multiline" => {
                if let Some(message) = batch.into_multiline() {
                    self.message(&message, label);
                }
            }
            _ => {
                for item in batch.items {
                    self.item(item, label);
                }
            }
        }
    }

    #[allow(clippy::too_many_lines)] // One line for each command.
    fn message(&mut self, message: &Message, label: Option<&str>) {
        let at = message.tag("time").and_then(time::parse).unwrap_or_else(time::now);
        match message.command.as_str() {
            "PING" => self.send(&Message::new("PONG", message.params.iter().cloned())),
            "ERROR" => self.link.error = Some(format::to_plain(message.last())),
            "CAP" => self.on_cap(message),
            "AUTHENTICATE" => self.on_authenticate(message),
            "900" => {
                self.account = Some(message.param(2).to_owned());
                self.changes.network = true;
            }
            "901" => {
                self.account = None;
                self.changes.network = true;
            }
            "903" | "907" => self.on_login_result(true, message),
            "902" | "904" | "905" | "906" => self.on_login_result(false, message),
            "908" => {}
            "001" => self.on_welcome(message),
            "005" => {
                let tokens = message.params.iter().skip(1).map(String::as_str);
                let count = message.params.len().saturating_sub(2);
                self.link.isupport.apply(tokens.take(count));
                self.network_name = self.link.isupport.network().map(format::clean);
                self.changes.network = true;
            }
            "375" => self.link.motd.clear(),
            "372" => {
                if self.link.motd.len() < 500 {
                    let text = message.last();
                    self.link.motd.push(text.strip_prefix("- ").unwrap_or(text).to_owned());
                }
            }
            "376" | "422" => {
                let motd = std::mem::take(&mut self.link.motd).join("\n");
                if !motd.trim().is_empty() {
                    self.event(SERVER, EventKind::Info, "", &motd, at);
                }
                self.on_ready();
            }
            "431" | "432" | "433" | "436" | "437" => self.on_nick_refused(message),
            "464" | "465" if self.phase != Phase::Online => {
                self.fail(Problem::Refused(message.last().to_owned()));
            }
            "332" => self.set_topic(message.param(1), message.last()),
            "331" => self.set_topic(message.param(1), ""),
            "353" => self.on_names(message),
            "366" => self.on_names_end(message.param(1)),
            "305" | "306" | "221" | "333" | "329" | "324" | "002" | "003" | "004" => {}
            "PRIVMSG" | "NOTICE" => self.on_text(message, label, at),
            "TAGMSG" => self.on_tags(message, at, true),
            "JOIN" => self.on_join(message, at),
            "PART" => self.on_leave(message.nick(), message.param(0), EventKind::Part, message.param(1), at),
            "KICK" => self.on_kick(message, at),
            "QUIT" => self.on_quit(message, at),
            "NICK" => self.on_nick(message, at),
            "TOPIC" => {
                self.set_topic(message.param(0), message.param(1));
                let key = self.fold(message.param(0));
                self.event(&key, EventKind::Topic, message.nick(), message.param(1), at);
            }
            "MODE" => self.on_mode(message, at),
            "AWAY" => {
                let away = !message.params.is_empty();
                self.each_member(message.nick(), |member| member.away = away);
            }
            "ACCOUNT" => {
                let account = Some(message.param(0)).filter(|a| *a != "*").map(str::to_owned);
                self.each_member(message.nick(), |member| member.account.clone_from(&account));
            }
            "INVITE" if self.is_me(message.param(0)) => {
                let (by, channel) = (message.nick().to_owned(), message.param(1).to_owned());
                self.changes.notices.push(Notice::Invited { by, channel });
            }
            "REDACT" => {
                let key = self.target_key(message, message.param(0));
                self.remove_message(&key, message.param(1));
            }
            "RENAME" => self.on_rename(message, at),
            "MARKREAD" => self.on_read_marker(message),
            "FAIL" => self.on_fail(message, label),
            "ACK" | "PONG" | "CHGHOST" | "SETNAME" | "INVITE" | "BATCH" => {}
            "WARN" | "NOTE" => self.event(SERVER, EventKind::Info, "", message.last(), at),
            code if code.len() == 3 && code.starts_with(['4', '5']) => {
                match label.and_then(|label| self.link.pending.remove(label)) {
                    Some((key, id)) => self.set_failed(&key, id, message.last()),
                    None => self.refused(message),
                }
            }
            code if code.starts_with(|c: char| c.is_ascii_digit()) => {
                // Answers such as those to WHOIS, as the server words them.
                let words = message.params.get(1..).unwrap_or_default().join(" ");
                self.event(SERVER, EventKind::Info, "", &words, at);
            }
            _ => {}
        }
    }

    /// Shows that something did not work.
    pub(super) fn refused(&mut self, message: &Message) {
        let words = message.params.get(1..).unwrap_or_default().join(" ");
        self.event(SERVER, EventKind::Info, "", &words, time::now());
        self.changes.notices.push(Notice::Refused(format::to_plain(&words)));
    }

    fn on_fail(&mut self, message: &Message, label: Option<&str>) {
        if let Some((key, id)) = label.and_then(|label| self.link.pending.remove(label)) {
            self.set_failed(&key, id, message.last());
            return;
        }
        if message.param(1) == "ACCOUNT_REQUIRED" && self.phase != Phase::Online {
            self.fail(Problem::AccountRequired);
            return;
        }
        if message.param(0) == "CHATHISTORY" {
            // Another try will not go better, and nobody asked for it.
            self.link.older.clear();
            return;
        }
        let text = format::to_plain(message.last());
        self.event(SERVER, EventKind::Info, "", &text, time::now());
        self.changes.notices.push(Notice::Refused(text));
    }

    fn set_failed(&mut self, key: &str, id: i64, reason: &str) {
        if let Some(buffer) = self.buffers.get_mut(key)
            && let Some(message) = buffer.messages.iter_mut().find(|m| m.id == id)
        {
            Arc::make_mut(message).delivery = Delivery::Failed(format::to_plain(reason));
            self.changes.messages.insert(key.to_owned());
        }
    }

    // --- messages ---

    /// The key of the conversation a message to `target` belongs to: for a
    /// direct message, that with the other person.
    fn target_key(&self, message: &Message, target: &str) -> String {
        let target = self.link.isupport.strip_status(target);
        if self.is_me(target) && !self.is_me(message.nick()) {
            self.fold(message.nick())
        } else {
            self.fold(target)
        }
    }

    /// Makes a message of a line, or `None` when there is nothing to show.
    fn chat_message(&self, message: &Message, at: i64) -> Option<ChatMessage> {
        let text = message.last();
        let notice = message.command == "NOTICE";
        let (kind, text) = match text.strip_prefix('\x01') {
            // A request to the program, such as VERSION. Ferrix does not
            // answer those: they tell strangers what somebody uses.
            Some(ctcp) => {
                let ctcp = ctcp.strip_suffix('\x01').unwrap_or(ctcp);
                (MessageKind::Action, ctcp.strip_prefix("ACTION ")?)
            }
            None if notice => (MessageKind::Notice, text),
            None => (MessageKind::Text, text),
        };
        let filled = |value: &&str| !value.is_empty();
        Some(ChatMessage {
            id: self.next_id(),
            msgid: message.tag("msgid").filter(filled).map(str::to_owned),
            time: at,
            nick: format::clean(message.nick()),
            account: message.tag("account").filter(filled).map(str::to_owned),
            kind,
            text: text.to_owned(),
            reply_to: reply_target(message).map(str::to_owned),
            own: self.is_me(message.nick()),
            bot: message.tag("bot").is_some(),
            ..ChatMessage::default()
        })
    }

    fn on_text(&mut self, message: &Message, label: Option<&str>, at: i64) {
        let from_server = message.source.as_ref().is_none_or(|s| s.user.is_none() && s.host.is_none());
        if from_server || self.phase != Phase::Online {
            self.event(SERVER, EventKind::Info, "", message.last(), at);
            return;
        }
        let Some(chat) = self.chat_message(message, at) else { return };
        if chat.own
            && let Some((key, id)) = label.and_then(|label| self.link.pending.remove(label))
        {
            self.confirm(&key, id, chat);
            return;
        }
        let target = self.link.isupport.strip_status(message.param(0));
        let name = if self.is_me(target) && !chat.own { message.nick() } else { target };
        // A new conversation: everything before this message counts as read.
        let key = self.ensure(name, at - 1);
        if chat.own {
            let waiting =
                self.buffers.get(&key).and_then(|b| b.unconfirmed(&chat.text).map(|i| b.messages[i].id));
            if let Some(id) = waiting {
                self.confirm(&key, id, chat);
                return;
            }
        }
        if let Some(nicks) = self.typing.get_mut(&key)
            && nicks.remove(&chat.nick).is_some()
        {
            self.changes.typing.insert(key.clone());
        }
        self.add_message(&key, chat);
    }

    /// Adds a message that is not known yet, and saves it.
    fn add_message(&mut self, key: &str, message: ChatMessage) {
        let open = self.open.as_deref() == Some(key);
        let Some(buffer) = self.buffers.get_mut(key) else { return };
        if message.msgid.as_deref().is_some_and(|msgid| buffer.position(msgid).is_some()) {
            return;
        }
        self.changes.store.push(StoreOp::Save { key: key.to_owned(), message: Arc::new(message.clone()) });
        buffer.insert(message);
        buffer.trim(open);
        self.changes.messages.insert(key.to_owned());
        self.recount(key);
    }

    /// The server has an own message. It gets the time and the place it has
    /// for everybody else.
    fn confirm(&mut self, key: &str, id: i64, confirmed: ChatMessage) {
        if let Some(buffer) = self.buffers.get_mut(key)
            && let Some(at) = buffer.messages.iter().position(|m| m.id == id)
        {
            buffer.messages.remove(at);
            let message = ChatMessage { id, ..confirmed };
            self.add_message(key, message);
            self.changes.messages.insert(key.to_owned());
        }
    }

    fn remove_message(&mut self, key: &str, msgid: &str) {
        if let Some(buffer) = self.buffers.get_mut(key)
            && let Some(at) = buffer.position(msgid)
        {
            buffer.messages.remove(at);
            self.changes.messages.insert(key.to_owned());
            self.recount(key);
        }
        // Also when it is not in memory.
        self.changes.store.push(StoreOp::Redact { key: key.to_owned(), msgid: msgid.to_owned() });
    }

    /// Reactions and who is writing. `live` is false for the history.
    fn on_tags(&mut self, message: &Message, at: i64, live: bool) {
        let key = self.target_key(message, message.param(0));
        let nick = format::clean(message.nick());
        for (tag, on) in [("+draft/react", true), ("+draft/unreact", false)] {
            let emoji = format::clean(message.tag(tag).unwrap_or_default());
            let Some(msgid) = reply_target(message) else { continue };
            if emoji.trim().is_empty() || emoji.len() > MAX_REACTION {
                continue;
            }
            let changed = self
                .buffers
                .get_mut(&key)
                .and_then(|b| b.find_mut(msgid))
                .is_some_and(|m| if on { m.react(&emoji, &nick) } else { m.unreact(&emoji, &nick) });
            if changed {
                self.changes.messages.insert(key.clone());
            }
            self.changes.store.push(StoreOp::React {
                key: key.clone(),
                msgid: msgid.to_owned(),
                emoji,
                nick: nick.clone(),
                on,
            });
        }
        if live && !self.is_me(message.nick()) && self.buffers.contains_key(&key) {
            let seconds = match message.tag("+typing") {
                Some("active") => 6,
                Some("paused") => 30,
                Some(_) => 0,
                None => return,
            };
            let nicks = self.typing.entry(key.clone()).or_default();
            if seconds == 0 {
                nicks.remove(&nick);
            } else if nicks.len() < 50 || nicks.contains_key(&nick) {
                nicks.insert(nick, at.max(time::now()) + seconds * 1000);
            }
            self.changes.typing.insert(key);
        }
    }

    // --- history ---

    /// Asks for the direct messages of the time away.
    pub(super) fn catch_up_direct(&mut self) {
        if !self.link.caps.has("draft/chathistory") {
            return;
        }
        let now = time::now();
        let known = self.buffers.values().filter(|b| b.kind == BufferKind::Direct).map(super::Buffer::newest);
        let since = known.max().filter(|&t| t > 0).unwrap_or(now - DIRECT_DAYS * 86_400_000);
        self.send(&Message::new(
            "CHATHISTORY",
            [
                "TARGETS".to_owned(),
                // A minute more, for a clock that is a little off.
                format!("timestamp={}", time::render(now + 60_000)),
                format!("timestamp={}", time::render(since)),
                "50".to_owned(),
            ],
        ));
    }

    fn on_targets(&mut self, batch: &Batch) {
        for item in &batch.items {
            let Item::Message(message) = item else { continue };
            let name = message.param(1);
            if message.command == "CHATHISTORY"
                && self.kind_of(name) == BufferKind::Direct
                && !self.is_me(name)
            {
                let key = self.ensure(name, 0);
                if self.link.caps.has("draft/read-marker") {
                    self.send(&Message::new("MARKREAD", [name]));
                }
                self.start_catch_up(&key);
            }
        }
    }

    fn start_catch_up(&mut self, key: &str) {
        if !self.link.caps.has("draft/chathistory") {
            return;
        }
        let Some(buffer) = self.buffers.get(key) else { return };
        let confirmed = |m: &&Arc<ChatMessage>| {
            m.delivery == Delivery::Confirmed && !matches!(m.kind, MessageKind::Event(_))
        };
        let known = buffer.messages.iter().rev().find(confirmed).map_or(0, |m| m.time);
        let name = buffer.name.clone();
        self.link.catch_up.insert(key.to_owned(), CatchUp { known, pages: 0 });
        self.send(&Message::new("CHATHISTORY", ["LATEST".into(), name, "*".into(), self.page_size()]));
    }

    fn on_history(&mut self, batch: Batch) {
        let key = self.fold(batch.params.first().map_or("", String::as_str));
        let end = batch.opening.tag("draft/chathistory-end").is_some();
        let mut page = Vec::new();
        let mut reactions = Vec::new();
        for item in batch.items {
            let message = match item {
                Item::Message(message) => message,
                Item::Batch(inner) if inner.kind == "draft/multiline" => match inner.into_multiline() {
                    Some(message) => message,
                    None => continue,
                },
                Item::Batch(_) => continue,
            };
            let at = message.tag("time").and_then(time::parse).unwrap_or(0);
            match message.command.as_str() {
                "PRIVMSG" | "NOTICE" => page.extend(self.chat_message(&message, at)),
                "TAGMSG" => reactions.push((message, at)),
                _ => {}
            }
        }
        let asked_older = self.link.older.remove(&key);
        let Some(buffer) = self.buffers.get_mut(&key) else { return };
        if asked_older && (end || page.is_empty()) {
            buffer.complete = true;
            self.changes.messages.insert(key.clone());
        }
        let first = page.first().map(|m| (m.time, selector(m)));
        let met = page.iter().any(|m| m.msgid.as_deref().is_some_and(|id| buffer.position(id).is_some()));
        let older = asked_older || self.link.catch_up.get(&key).is_some_and(|state| state.pages > 0);
        self.merge(&key, page, older);
        for (message, at) in reactions {
            self.on_tags(&message, at, false);
        }
        // Newest first: go on until this meets what is known from before.
        if let Some(mut state) = self.link.catch_up.remove(&key)
            && let Some((oldest, selector)) = first
            && state.known > 0
            && !met
            && oldest > state.known
            && !end
            && state.pages < CATCH_UP_PAGES
        {
            state.pages += 1;
            self.link.catch_up.insert(key.clone(), state);
            let name = self.buffers.get(&key).map(|b| b.name.clone()).unwrap_or_default();
            self.send(&Message::new("CHATHISTORY", ["BEFORE".into(), name, selector, self.page_size()]));
        }
    }

    /// Adds messages of the history to those that are there. An `older` page
    /// belongs before messages of the same millisecond.
    fn merge(&mut self, key: &str, page: Vec<ChatMessage>, older: bool) {
        let mut next = 0;
        for message in page {
            let Some(buffer) = self.buffers.get_mut(key) else { return };
            if message.msgid.as_deref().is_some_and(|id| buffer.position(id).is_some()) {
                continue;
            }
            // An own message whose fate was unclear did arrive after all. The
            // same text from long ago is another message.
            if message.own
                && let Some(at) = buffer.unconfirmed(&message.text)
                && message.time >= buffer.messages[at].time - 120_000
            {
                let id = buffer.messages[at].id;
                self.confirm(key, id, message);
                continue;
            }
            let op = StoreOp::Save { key: key.to_owned(), message: Arc::new(message.clone()) };
            self.changes.store.push(op);
            // What is older than the window belongs to the database only, if
            // that has more messages in between.
            let fits =
                buffer.store_exhausted || buffer.messages.first().is_none_or(|m| message.time >= m.time);
            if fits {
                if older {
                    next = buffer.insert_older(message, next) + 1;
                } else {
                    buffer.insert(message);
                }
                self.changes.messages.insert(key.to_owned());
            }
        }
        self.recount(key);
    }

    fn on_read_marker(&mut self, message: &Message) {
        let key = self.fold(message.param(0));
        let Some(at) = message.param(1).strip_prefix("timestamp=").and_then(time::parse) else { return };
        if let Some(buffer) = self.buffers.get_mut(&key)
            && (at > buffer.read || buffer.read_unknown)
        {
            buffer.read = at;
            buffer.read_unknown = false;
            self.changes.store.push(StoreOp::Read { key: key.clone(), time: at });
            self.recount(&key);
        }
    }

    // --- channels and their members ---

    fn on_join(&mut self, message: &Message, at: i64) {
        let name = message.param(0);
        let nick = message.nick();
        if self.is_me(nick) {
            let fresh = !self.buffers.contains_key(&self.fold(name));
            let key = self.ensure(name, at - 1);
            if let Some(buffer) = self.buffers.get_mut(&key) {
                buffer.joined = true;
                buffer.members.clear();
                buffer.read_unknown = fresh;
            }
            self.changes.buffers = true;
            if self.show_joined.as_ref() == Some(&key) {
                self.changes.show = self.show_joined.take();
            }
            self.start_catch_up(&key);
            return;
        }
        let key = self.fold(name);
        let member = Member {
            nick: format::clean(nick),
            account: Some(message.param(1)).filter(|a| !matches!(*a, "" | "*")).map(str::to_owned),
            ..Member::default()
        };
        let folded = self.fold(nick);
        if let Some(buffer) = self.buffers.get_mut(&key) {
            buffer.members.insert(folded, member);
            self.changes.members.insert(key.clone());
            self.event(&key, EventKind::Join, nick, "", at);
        }
    }

    fn on_leave(&mut self, nick: &str, channel: &str, kind: EventKind, text: &str, at: i64) {
        let key = self.fold(channel);
        let me = self.is_me(nick);
        let folded = self.fold(nick);
        let Some(buffer) = self.buffers.get_mut(&key) else { return };
        if me {
            buffer.joined = false;
            buffer.members.clear();
            self.changes.buffers = true;
        } else {
            buffer.members.remove(&folded);
        }
        self.changes.members.insert(key.clone());
        self.event(&key, kind, nick, text, at);
    }

    fn on_kick(&mut self, message: &Message, at: i64) {
        let (channel, victim) = (message.param(0), message.param(1));
        let key = self.fold(channel);
        let (me, folded) = (self.is_me(victim), self.fold(victim));
        let Some(buffer) = self.buffers.get_mut(&key) else { return };
        buffer.members.remove(&folded);
        if me {
            buffer.joined = false;
            buffer.members.clear();
            self.changes.buffers = true;
        }
        self.changes.members.insert(key.clone());
        let text = match message.param(2) {
            "" => victim.to_owned(),
            reason => format!("{victim} ({reason})"),
        };
        self.event(&key, EventKind::Kick, message.nick(), &text, at);
    }

    fn on_quit(&mut self, message: &Message, at: i64) {
        let folded = self.fold(message.nick());
        for key in self.channels_of(&folded) {
            if let Some(buffer) = self.buffers.get_mut(&key) {
                buffer.members.remove(&folded);
            }
            self.changes.members.insert(key.clone());
            self.event(&key, EventKind::Quit, message.nick(), message.param(0), at);
        }
    }

    fn on_nick(&mut self, message: &Message, at: i64) {
        let (old, new) = (message.nick(), message.param(0));
        let (from, to) = (self.fold(old), self.fold(new));
        if self.is_me(old) {
            new.clone_into(&mut self.nick);
            self.changes.network = true;
        }
        for key in self.channels_of(&from) {
            if let Some(buffer) = self.buffers.get_mut(&key)
                && let Some(mut member) = buffer.members.remove(&from)
            {
                member.nick = format::clean(new);
                buffer.members.insert(to.clone(), member);
            }
            self.changes.members.insert(key.clone());
            self.event(&key, EventKind::Nick, old, new, at);
        }
        // A conversation stays with its name: who has the old nick next is
        // somebody else, and so may be who takes the new one.
    }

    fn channels_of(&self, folded: &str) -> Vec<String> {
        let has = |(key, buffer): (&String, &super::Buffer)| {
            buffer.members.contains_key(folded).then(|| key.clone())
        };
        self.buffers.iter().filter_map(has).collect()
    }

    fn each_member(&mut self, nick: &str, change: impl Fn(&mut Member)) {
        let folded = self.fold(nick);
        for key in self.channels_of(&folded) {
            if let Some(member) = self.buffers.get_mut(&key).and_then(|b| b.members.get_mut(&folded)) {
                change(member);
                self.changes.members.insert(key);
            }
        }
    }

    fn set_topic(&mut self, channel: &str, topic: &str) {
        let key = self.fold(channel);
        if let Some(buffer) = self.buffers.get_mut(&key) {
            topic.clone_into(&mut buffer.topic);
            self.changes.buffers = true;
        }
    }

    fn on_names(&mut self, message: &Message) {
        let key = self.fold(message.param(2));
        let prefixes: String = self.link.isupport.ranks().iter().map(|&(_, prefix)| prefix).collect();
        let Some(buffer) = self.buffers.get_mut(&key) else { return };
        let names = buffer.names.get_or_insert_default();
        for entry in message.last().split_ascii_whitespace() {
            let rest = entry.trim_start_matches(|c| prefixes.contains(c));
            let nick = rest.split('!').next().unwrap_or(rest);
            names.push(Member {
                nick: format::clean(nick),
                prefixes: entry[..entry.len() - rest.len()].to_owned(),
                ..Member::default()
            });
        }
    }

    fn on_names_end(&mut self, channel: &str) {
        let key = self.fold(channel);
        let casemapping = self.link.isupport.casemapping();
        let Some(buffer) = self.buffers.get_mut(&key) else { return };
        let Some(names) = buffer.names.take() else { return };
        let mut before = std::mem::take(&mut buffer.members);
        for mut member in names {
            let folded = casemapping.fold(&member.nick);
            // NAMES says nothing about these two.
            if let Some(old) = before.remove(&folded) {
                member.account = old.account;
                member.away = old.away;
            }
            buffer.members.insert(folded, member);
        }
        self.changes.members.insert(key);
    }

    fn on_mode(&mut self, message: &Message, at: i64) {
        let key = self.fold(message.param(0));
        let Some(buffer) = self.buffers.get(&key) else { return };
        if buffer.kind != BufferKind::Channel {
            return;
        }
        let ranks = self.link.isupport.ranks();
        let mut params = message.params.iter().skip(2);
        let mut on = true;
        for letter in message.param(1).chars() {
            let kind = match letter {
                '+' | '-' => {
                    on = letter == '+';
                    continue;
                }
                letter => self.link.isupport.mode_kind(letter),
            };
            let takes_param = match kind {
                Some(ModeKind::List | ModeKind::Always | ModeKind::Rank) => true,
                Some(ModeKind::WhenSet) => on,
                Some(ModeKind::Flag) | None => false,
            };
            let param = if takes_param { params.next() } else { None };
            let rank = ranks.iter().find(|&&(mode, _)| mode == letter);
            if let (Some(&(_, prefix)), Some(nick)) = (rank, param) {
                let folded = self.fold(nick);
                if let Some(member) = self.buffers.get_mut(&key).and_then(|b| b.members.get_mut(&folded)) {
                    let has = |p: char| if p == prefix { on } else { member.prefixes.contains(p) };
                    member.prefixes = ranks.iter().map(|&(_, p)| p).filter(|&p| has(p)).collect();
                    self.changes.members.insert(key.clone());
                }
            }
        }
        let text = message.params.get(1..).unwrap_or_default().join(" ");
        self.event(&key, EventKind::Mode, message.nick(), &text, at);
    }

    fn on_rename(&mut self, message: &Message, at: i64) {
        let (from, name) = (self.fold(message.param(0)), message.param(1));
        let to = self.fold(name);
        if name.is_empty() {
            return;
        }
        let Some(mut buffer) = self.buffers.remove(&from) else { return };
        name.clone_into(&mut buffer.name);
        self.buffers.insert(to.clone(), buffer);
        if self.open.as_ref() == Some(&from) {
            self.changes.show = Some(to.clone());
        }
        self.changes.buffers = true;
        let op = StoreOp::Rename { from, to: to.clone(), name: name.to_owned() };
        self.changes.store.push(op);
        self.event(&to, EventKind::Rename, message.nick(), name, at);
    }
}

/// The message a line answers or reacts to.
fn reply_target(message: &Message) -> Option<&str> {
    ["+reply", "+draft/reply"].iter().find_map(|tag| message.tag(tag)).filter(|id| !id.is_empty())
}
