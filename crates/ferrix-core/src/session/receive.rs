//! What the server sends.

use std::sync::Arc;

use ferrix_e2ee::MESSAGE_TAG;
use ferrix_irc::{Message, format, time};
use ferrix_storage::{ChatMessage, Delivery, EventKind, MessageKind, Seal, Sealed};

use super::{BufferKind, CatchUp, Member, Notice, Phase, SERVER, Session, StoreOp, selector};
use super::{ask, bots, channel};
use crate::batch::{Batch, Item};
use crate::config::Problem;

/// How many pages are loaded for a channel after a time away. What is older
/// stays on the server.
const CATCH_UP_PAGES: u32 = 10;

/// How far back direct messages are looked for on the first connection.
const DIRECT_DAYS: i64 = 7;

/// The longest reaction that is shown: one emoji can have many code points.
const MAX_REACTION: usize = 64;

/// The length and the waveform of a voice message.
pub(super) const VOICE: &str = "+ferrix.chat/voice";
/// Who wrote is an operator of the server.
const OPER: &str = "draft/oper";
pub(super) const MAX_VOICE: usize = 512;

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
                let label = own.as_deref().or(label);
                if let Some(asked) = label.and_then(|label| self.link.asked.remove(label)) {
                    self.answered(asked, &[message]);
                } else {
                    self.message(&message, label);
                }
            }
            Item::Batch(batch) => self.batch(batch, label),
        }
    }

    fn batch(&mut self, batch: Batch, label: Option<&str>) {
        let own = batch.opening.tag("label").map(str::to_owned);
        let label = own.as_deref().or(label);
        if let Some(asked) = label.and_then(|label| self.link.asked.remove(label)) {
            let mut answer = Vec::new();
            ask::lines(Item::Batch(batch), &mut answer);
            self.answered(asked, &answer);
            return;
        }
        match batch.kind.as_str() {
            "draft/bot-cmds" => {
                let mut list = Vec::new();
                ask::lines(Item::Batch(batch), &mut list);
                self.on_bot_list(&list);
            }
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
    pub(super) fn message(&mut self, message: &Message, label: Option<&str>) {
        let at = message.tag("time").and_then(time::parse).unwrap_or_else(time::now);
        self.link.msgid = message.tag("msgid").filter(|id| !id.is_empty()).map(str::to_owned);
        if self.call_line(message) {
            return;
        }
        if message.tag(OPER).is_some() {
            self.on_oper(message.nick());
        }
        match message.command.as_str() {
            "PING" => self.send(&Message::new("PONG", message.params.iter().cloned())),
            "ERROR" => self.link.error = Some(format::to_plain(message.last())),
            "CAP" => self.on_cap(message),
            "AUTHENTICATE" => self.on_authenticate(message),
            "900" => {
                self.account = Some(message.param(2).to_owned());
                self.changes.network = true;
                self.check_secrets();
            }
            "901" => {
                self.account = None;
                self.changes.network = true;
                self.check_secrets();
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
                self.check_secrets();
                self.sync_push();
            }
            "WEBPUSH" => self.on_push(message.param(0), message.param(1)),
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
            "305" => self.away = None,
            "324" => {
                let key = self.fold(message.param(1));
                if let Some(buffer) = self.buffers.get_mut(&key) {
                    buffer.modes.clear();
                }
                self.apply_modes(&key, message.params.get(2..).unwrap_or_default());
            }
            "306" | "221" | "333" | "329" | "002" | "003" | "004" => {}
            "730" | "731" => self.on_monitor(message, message.command == "730"),
            "732" | "733" | "734" | "965" | "770" | "771" => {}
            "964" => channel::learn_names(&mut self.link.mode_names, message),
            "761" => self.on_metadata(message.param(1), message.param(2), Some(message.param(4))),
            "766" => self.on_metadata(message.param(1), message.param(2), None),
            "METADATA" => {
                let value = message.params.get(3).map(String::as_str);
                self.on_metadata(message.param(0), message.param(1), value);
            }
            "774" => self.sync_later(message.param(1), message.param(2).parse().unwrap_or(0), time::now()),
            "475" => self.tell(Notice::KeyWanted { channel: message.param(1).to_owned() }),
            "PROP" => self.on_prop(message, at),
            "WALLOPS" => {
                let (by, text) = (format::clean(message.nick()), format::to_plain(message.last()));
                self.event(SERVER, EventKind::Wallops, &by, &text, at);
                self.tell(Notice::Wallops { by, text });
            }
            "CMDSLIST" => {
                for item in message.params.iter().flat_map(|param| param.split(' ')) {
                    match (item.strip_prefix('+'), item.strip_prefix('-')) {
                        (Some(name), _) if self.link.commands.len() < 1000 => {
                            self.link.commands.insert(name.to_ascii_lowercase());
                        }
                        (_, Some(name)) => {
                            self.link.commands.remove(&name.to_ascii_lowercase());
                        }
                        _ => {}
                    }
                }
            }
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
                let key = self.fold(message.nick());
                if let Some(buffer) = self.buffers.get_mut(&key) {
                    buffer.away = away;
                    self.changes.buffers = true;
                }
            }
            "ACCOUNT" => {
                let account = Some(message.param(0)).filter(|a| *a != "*").map(str::to_owned);
                self.each_member(message.nick(), |member| member.account.clone_from(&account));
            }
            "INVITE" if self.is_me(message.param(0)) => {
                let (by, channel) = (message.nick().to_owned(), message.param(1).to_owned());
                if !self.is_ignored(&by, message.tag("account")) {
                    self.changes.notices.push(Notice::Invited { by, channel });
                }
            }
            "INVITE" => {
                let key = self.fold(message.param(1));
                self.event(&key, EventKind::Invite, message.nick(), message.param(0), at);
            }
            "REDACT" => {
                let key = self.target_key(message, message.param(0));
                self.remove_message(&key, message.param(1));
            }
            "RENAME" => self.on_rename(message, at),
            "KEYS" => self.on_keys(message),
            "MARKREAD" => self.on_read_marker(message),
            "FAIL" => self.on_fail(message, label),
            "ACK" | "PONG" | "CHGHOST" | "SETNAME" | "BATCH" => {}
            // A token among them is nobody's to read.
            "NOTE" if message.param(0) == "ACCOUNT" && message.param(1).contains("TOKEN") => {}
            "NOTE" if self.on_bot_note(message, at) => {}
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
        // An empty field of a profile is no mistake.
        if message.param(0) == "METADATA" && message.param(1) == "KEY_NOT_SET" {
            self.on_metadata(message.param(2), message.param(3), None);
            return;
        }
        if message.param(0) == "KEYS" {
            // Only the last line of an upload has a label.
            if matches!(message.param(2), "DATA" | "TO") && self.link.facts.trouble.len() < 10 {
                self.link.facts.trouble.push(message.clone());
            }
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
    pub(super) fn target_key(&self, message: &Message, target: &str) -> String {
        let target = self.link.isupport.strip_status(target);
        if self.is_me(target) && !self.is_me(message.nick()) {
            self.fold(message.nick())
        } else {
            self.fold(target)
        }
    }

    /// Makes a message of a line, or `None` when there is nothing to show.
    pub(super) fn chat_message(&self, message: &Message, at: i64) -> Option<ChatMessage> {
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
        let sealed = message.tag(MESSAGE_TAG).filter(filled);
        let msgid = message.tag("msgid").filter(filled);
        Some(ChatMessage {
            id: msgid.and_then(|id| self.found_ids.get(id).copied()).unwrap_or_else(|| self.next_id()),
            msgid: msgid.map(str::to_owned),
            time: at,
            nick: format::clean(message.nick()),
            account: message.tag("account").filter(filled).map(str::to_owned),
            kind,
            // What is there for other clients is not what was said.
            text: if sealed.is_some() { String::new() } else { text.to_owned() },
            sealed: sealed.map(|value| Arc::new(Sealed { seal: Seal::Waiting, value: value.to_owned() })),
            reply_to: reply_target(message).map(str::to_owned),
            own: self.is_me(message.nick()),
            bot: message.tag("bot").is_some(),
            voice: message.tag(VOICE).filter(|v| filled(v) && v.len() <= MAX_VOICE).map(str::to_owned),
            ..ChatMessage::default()
        })
    }

    fn on_text(&mut self, message: &Message, label: Option<&str>, at: i64) {
        let from_server = message.source.as_ref().is_none_or(|s| s.user.is_none() && s.host.is_none());
        if from_server && message.command == "NOTICE" && self.on_staff_event(message.last(), at) {
            return;
        }
        if from_server || self.phase != Phase::Online {
            self.event(SERVER, EventKind::Info, "", message.last(), at);
            return;
        }
        let Some(mut chat) = self.chat_message(message, at) else { return };
        if chat.own
            && let Some((key, id)) = label.and_then(|label| self.link.pending.remove(label))
        {
            if chat.sealed.is_some() {
                self.confirm_sealed(&key, id, chat);
            } else {
                self.confirm(&key, id, chat);
            }
            return;
        }
        let target = self.link.isupport.strip_status(message.param(0));
        let to_me = self.is_me(target) && !chat.own;
        if to_me && self.is_ignored(&chat.nick, chat.account.as_deref()) {
            return;
        }
        // The answer of a bot to this person alone stands where they asked.
        if let Some(place) = self.place_of_call(chat.reply_to.as_deref()).filter(|_| to_me)
            && self.buffers.contains_key(&place)
        {
            self.on_steps(message, at);
            chat.aside = self.buffers.get(&place).is_some_and(|b| b.kind == BufferKind::Channel);
            self.add_message(&place, chat);
            return;
        }
        let name = if to_me { message.nick() } else { target };
        // A new conversation: everything before this message counts as read.
        let key = self.ensure(name, at - 1);
        if chat.own && chat.sealed.is_none() {
            let waiting = self
                .buffers
                .get(&key)
                .and_then(|b| b.unconfirmed(&chat.text, &[Delivery::Sending]).map(|i| b.messages[i].id));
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
        let before = self.buffers.get(&key).map_or(0, |b| b.calling());
        let msgid = chat.msgid.clone();
        if chat.sealed.is_some() {
            if self.add_message(&key, chat.clone()) {
                self.open_line(&key, chat, true, false);
            }
            return;
        }
        self.add_message(&key, chat);
        if let Some(buffer) = self.buffers.get(&key).filter(|b| b.calling() > before)
            && let Some(last) = buffer.messages.iter().rev().find(|m| m.msgid == msgid)
        {
            self.changes.notices.push(Notice::Mentioned {
                direct: buffer.kind == BufferKind::Direct,
                conversation: buffer.name.clone(),
                message: Arc::clone(last),
                key: key.clone(),
            });
        }
        self.on_steps(message, at);
    }

    /// Adds a message that is not known yet, and saves it. Says whether it is
    /// new.
    pub(super) fn add_message(&mut self, key: &str, message: ChatMessage) -> bool {
        let open = self.open.as_deref() == Some(key);
        let Some(buffer) = self.buffers.get_mut(key) else { return false };
        if message.msgid.as_deref().is_some_and(|msgid| buffer.position(msgid).is_some()) {
            return false;
        }
        // What cannot be read yet is saved with what it says.
        let waiting = message.sealed.as_ref().is_some_and(|sealed| sealed.seal == Seal::Waiting);
        if !message.aside && !waiting {
            let op = StoreOp::Save { key: key.to_owned(), message: Arc::new(message.clone()) };
            self.changes.store.push(op);
        }
        buffer.insert(message);
        buffer.trim(open);
        self.changes.messages.insert(key.to_owned());
        self.recount(key);
        true
    }

    /// The server has an own message. It gets the time and the place it has
    /// for everybody else.
    pub(super) fn confirm(&mut self, key: &str, id: i64, confirmed: ChatMessage) {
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
        self.forget_sealed(msgid);
        // Also when it is not in memory.
        self.changes.store.push(StoreOp::Redact { key: key.to_owned(), msgid: msgid.to_owned() });
    }

    /// Reactions and who is writing. `live` is false for the history.
    fn on_tags(&mut self, message: &Message, at: i64, live: bool) {
        let key = self.target_key(message, message.param(0));
        let nick = format::clean(message.nick());
        if self.is_ignored(&nick, message.tag("account")) {
            return;
        }
        if live && self.on_bot_tags(message, at) {
            return;
        }
        if let Some(call) = message.tag(bots::CALL) {
            self.on_call(message, call, at);
            return;
        }
        if live {
            self.on_steps(message, at);
            self.on_preview(message, &key);
        }
        if message.tag(MESSAGE_TAG).is_some() {
            if self.buffers.contains_key(&key) {
                self.open_reaction(&key, message, at, live);
            }
            return;
        }
        for (tag, on) in [("+draft/react", true), ("+draft/unreact", false)] {
            let emoji = format::clean(message.tag(tag).unwrap_or_default());
            let Some(msgid) = reply_target(message) else { continue };
            self.apply_reaction(&key, msgid, &emoji, &nick, on);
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

    pub(super) fn apply_reaction(&mut self, key: &str, msgid: &str, emoji: &str, nick: &str, on: bool) {
        let emoji = format::clean(emoji);
        if emoji.trim().is_empty() || emoji.len() > MAX_REACTION {
            return;
        }
        let changed = self
            .buffers
            .get_mut(key)
            .and_then(|b| b.find_mut(msgid))
            .is_some_and(|m| if on { m.react(&emoji, nick) } else { m.unreact(&emoji, nick) });
        if changed {
            self.changes.messages.insert(key.to_owned());
        }
        let (key, msgid, nick) = (key.to_owned(), msgid.to_owned(), nick.to_owned());
        self.changes.store.push(StoreOp::React { key, msgid, emoji, nick, on });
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
                && !self.is_ignored(name, None)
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
        let mut deleted = Vec::new();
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
                "REDACT" => deleted.push(message.param(1).to_owned()),
                _ => page.extend(self.past_event(&message, at)),
            }
        }
        let asked_older = self.link.older.remove(&key);
        let Some(buffer) = self.buffers.get_mut(&key) else { return };
        if asked_older && (end || page.is_empty()) {
            buffer.complete = true;
            self.changes.messages.insert(key.clone());
        }
        let first = page.first().map(|m| (m.time, selector(m)));
        let older = asked_older || self.link.catch_up.get(&key).is_some_and(|state| state.pages > 0);
        self.merge(&key, page, older);
        for (message, at) in reactions {
            self.on_tags(&message, at, false);
        }
        for msgid in deleted {
            self.remove_message(&key, &msgid);
        }
        // Newest first: go on until this meets what is known from before.
        if let Some(mut state) = self.link.catch_up.remove(&key)
            && let Some((oldest, selector)) = first
            && state.known > 0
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
                && message.sealed.is_none()
                && let Some(at) = buffer.unconfirmed(&message.text, &[Delivery::Sending, Delivery::Unknown])
                && message.time >= buffer.messages[at].time - 120_000
            {
                let id = buffer.messages[at].id;
                self.confirm(key, id, message);
                continue;
            }
            let sealed = message.sealed.is_some().then(|| message.clone());
            if sealed.is_none() && !matches!(message.kind, MessageKind::Event(_)) {
                let op = StoreOp::Save { key: key.to_owned(), message: Arc::new(message.clone()) };
                self.changes.store.push(op);
            }
            // What is older than the window belongs to the database only, if
            // that has more messages in between.
            let fits = buffer.store_exhausted || buffer.oldest().is_none_or(|m| message.time >= m.time);
            if fits {
                if older {
                    next = buffer.insert_older(message, next) + 1;
                } else {
                    buffer.insert(message);
                }
                self.changes.messages.insert(key.to_owned());
            }
            if let Some(message) = sealed {
                self.open_line(key, message, false, false);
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
            self.link.looked.remove(&key);
            self.forget_modes(&key);
            self.learn_modes(&key);
            if let Some(channel_key) = self.joining.remove(&key) {
                if let Some(buffer) = self.buffers.get_mut(&key) {
                    buffer.channel_key = Some(channel_key.clone());
                }
                self.changes
                    .store
                    .push(StoreOp::ChannelKey { key: key.clone(), channel_key: Some(channel_key) });
            }
            self.changes.buffers = true;
            if self.show_joined.as_ref() == Some(&key) {
                self.changes.show = self.show_joined.take();
            }
            self.start_catch_up(&key);
            self.send_queued(&key);
            return;
        }
        let key = self.fold(name);
        let member = Member {
            nick: format::clean(nick),
            account: Some(message.param(1)).filter(|a| !matches!(*a, "" | "*")).map(str::to_owned),
            bot: message.tag("bot").is_some(),
            oper: message.tag(OPER).is_some(),
            id: self.next_id(),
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
        self.left(nick);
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
        self.event(&key, EventKind::Kick, message.nick(), &kick_text(victim, message.param(2)), at);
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
        self.left(message.nick());
        self.forget_person(&folded);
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
        if let Some(profile) = self.profiles.remove(&from) {
            self.profiles.insert(to.clone(), profile);
            self.changes.profiles = true;
        }
        self.rename_bot(old, new);
        self.forget_person(&from);
        self.forget_person(&to);
        let mapping = self.link.isupport.casemapping();
        let account = self.account_of(new);
        if self.ignored.renamed(mapping, old, new, account.as_deref()) {
            self.ignored_changed();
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

    /// Somebody is an operator of the server.
    fn on_oper(&mut self, nick: &str) {
        let folded = self.fold(nick);
        for (key, buffer) in &mut self.buffers {
            if let Some(member) = buffer.members.get_mut(&folded).filter(|member| !member.oper) {
                member.oper = true;
                self.changes.members.insert(key.clone());
            }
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
        let ids = Arc::clone(&self.ids);
        let Some(buffer) = self.buffers.get_mut(&key) else { return };
        let Some(names) = buffer.names.take() else { return };
        let mut before = std::mem::take(&mut buffer.members);
        for mut member in names {
            let folded = casemapping.fold(&member.nick);
            // NAMES says nothing about these two.
            if let Some(old) = before.remove(&folded) {
                member.account = old.account;
                member.away = old.away;
                member.bot = old.bot;
                member.oper = old.oper;
                member.id = old.id;
            } else {
                member.id = ids.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
            buffer.members.insert(folded, member);
        }
        self.changes.members.insert(key.clone());
        self.pump(&key);
        if self.open.as_ref() == Some(&key) {
            self.look(&key);
        }
    }

    fn on_mode(&mut self, message: &Message, at: i64) {
        if self.is_me(message.param(0)) {
            self.on_own_modes(message.param(1));
            return;
        }
        let key = self.fold(message.param(0));
        let Some(buffer) = self.buffers.get(&key) else { return };
        if buffer.kind != BufferKind::Channel {
            return;
        }
        self.apply_modes(&key, message.params.get(1..).unwrap_or_default());
        let text = message.params.get(1..).unwrap_or_default().join(" ");
        self.event(&key, EventKind::Mode, message.nick(), &text, at);
    }

    /// Somebody is in none of the common channels any more.
    fn left(&mut self, nick: &str) {
        let folded = self.fold(nick);
        if self.channels_of(&folded).is_empty() {
            self.forget_bot(nick);
        }
    }

    /// `730` and `731`: who came and who went.
    fn on_monitor(&mut self, message: &Message, online: bool) {
        for entry in message.last().split(',') {
            let key = self.fold(entry.split('!').next().unwrap_or(entry));
            if let Some(buffer) = self.buffers.get_mut(&key)
                && buffer.kind == BufferKind::Direct
            {
                buffer.online = Some(online);
                buffer.away &= online;
                self.changes.buffers = true;
            }
        }
    }

    /// What the server found out about a link. Only a server sends these.
    fn on_preview(&mut self, message: &Message, key: &str) {
        let title = format::to_plain(message.tag("obsidianirc/link-preview-title").unwrap_or_default());
        let from_server = message.source.as_ref().is_none_or(|source| source.user.is_none());
        let Some(msgid) = reply_target(message).filter(|_| from_server && !title.is_empty()) else { return };
        let preview = ferrix_storage::Preview {
            title: title.chars().take(300).collect(),
            snippet: format::to_plain(message.tag("obsidianirc/link-preview-snippet").unwrap_or_default())
                .chars()
                .take(600)
                .collect(),
            image: message.tag("obsidianirc/link-preview-meta").unwrap_or_default().to_owned(),
        };
        let found = self.buffers.get_mut(key).and_then(|b| b.find_mut(msgid));
        if let Some(found) = found.filter(|m| m.sealed.is_none()) {
            found.preview = Some(Arc::new(preview));
            self.changes.messages.insert(key.to_owned());
        }
    }

    /// Something that happened in a channel, from the history.
    fn past_event(&self, message: &Message, at: i64) -> Option<ChatMessage> {
        let rest = |from: usize| message.params.get(from..).unwrap_or_default().join(" ");
        let (kind, text) = match message.command.as_str() {
            "JOIN" => (EventKind::Join, String::new()),
            "PART" => (EventKind::Part, message.param(1).to_owned()),
            "QUIT" => (EventKind::Quit, message.param(0).to_owned()),
            "NICK" => (EventKind::Nick, message.param(0).to_owned()),
            "TOPIC" => (EventKind::Topic, message.param(1).to_owned()),
            "MODE" | "PROP" => (EventKind::Mode, rest(1)),
            "RENAME" => (EventKind::Rename, message.param(1).to_owned()),
            "INVITE" => (EventKind::Invite, message.param(0).to_owned()),
            "KICK" => (EventKind::Kick, kick_text(message.param(1), message.param(2))),
            _ => return None,
        };
        // Without an id it could not be told from the same event seen live.
        let msgid = message.tag("msgid").filter(|id| !id.is_empty())?;
        Some(ChatMessage {
            id: self.next_id(),
            msgid: Some(msgid.to_owned()),
            time: at,
            nick: format::clean(message.nick()),
            kind: MessageKind::Event(kind),
            text,
            ..ChatMessage::default()
        })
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
        self.rename_secret(&from, &to);
        let op = StoreOp::Rename { from, to: to.clone(), name: name.to_owned() };
        self.changes.store.push(op);
        self.event(&to, EventKind::Rename, message.nick(), name, at);
    }
}

fn kick_text(victim: &str, reason: &str) -> String {
    if reason.is_empty() { victim.to_owned() } else { format!("{victim} ({reason})") }
}

/// The message a line answers or reacts to.
fn reply_target(message: &Message) -> Option<&str> {
    ["+reply", "+draft/reply"].iter().find_map(|tag| message.tag(tag)).filter(|id| !id.is_empty())
}
