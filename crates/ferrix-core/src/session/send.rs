//! What the person sends.

use std::sync::Arc;

use ferrix_irc::message::{MAX_BODY, split_text};
use ferrix_irc::{Message, time};
use ferrix_storage::{ChatMessage, Delivery, MessageKind, Seal, Sealed};

use super::secret::What;
use super::{Notice, Phase, Session, StoreOp};
use crate::answer::{Act, Question};
use crate::buffer::BufferKind;
use crate::input::Input;

/// What the server puts before a message besides the nickname: the longest
/// user name and host in use, and the signs between them.
const SOURCE_ROOM: usize = 1 + 1 + 12 + 1 + 63 + 1;

/// What waited longer than this, in milliseconds, is not sent by itself any
/// more: it may not fit any longer.
const STALE: i64 = 24 * 60 * 60_000;

/// How often others are told that somebody goes on writing.
const TYPING_EVERY: i64 = 3_000;

impl Session {
    /// Does what was written into the input field of a conversation. Returns
    /// whether it was taken; if not, the text should stay there.
    pub fn input(&mut self, key: &str, input: Input, reply_to: Option<&str>) -> bool {
        if self.phase != Phase::Online {
            let (text, kind) = match input {
                Input::Say(text) => (text, MessageKind::Text),
                Input::Action(text) => (text, MessageKind::Action),
                _ => return false,
            };
            return self.queue(key, &text, kind, reply_to, None);
        }
        let Some(buffer) = self.buffers.get(key) else { return false };
        let (kind, name, joined) = (buffer.kind, buffer.name.clone(), buffer.joined);
        let act = match &input {
            Input::Kick(nick, reason) => {
                Some(Act::Kick { nick: nick.clone(), reason: reason.clone(), member: None })
            }
            Input::Ban { who, mute, minutes } => {
                Some(Act::Ban { who: who.clone(), mute: *mute, minutes: *minutes, kick: false, member: None })
            }
            Input::Unban { who, mute } => Some(Act::Unban { who: who.clone(), mute: *mute }),
            Input::Rank { mode, on, nicks } => {
                Some(Act::Rank { nicks: nicks.clone(), mode: *mode, on: *on, member: None })
            }
            _ => None,
        };
        if let Some(act) = act {
            self.act(key, act);
            return kind == BufferKind::Channel;
        }
        let can_talk = kind == BufferKind::Direct || joined;
        let in_channel = kind == BufferKind::Channel;
        match input {
            Input::Say(text) if can_talk => self.say(key, &text, MessageKind::Text, reply_to),
            Input::Action(text) if can_talk => self.say(key, &text, MessageKind::Action, reply_to),
            Input::Join(channels, channel_key) => {
                self.changes.show = channels.split(',').next().map(|name| self.fold(name));
                // Kept once the server has let us in with them.
                for (name, key) in
                    channels.split(',').zip(channel_key.iter().flat_map(|keys| keys.split(',')))
                {
                    self.joining.insert(self.fold(name), key.to_owned());
                }
                self.send(&Message::new("JOIN", std::iter::once(channels).chain(channel_key)));
            }
            Input::Part(reason) if kind != BufferKind::Server => self.close(key, &reason),
            Input::Query(nick, text) => {
                let other = self.ensure(&nick, time::now());
                self.changes.show = Some(other.clone());
                if !text.is_empty() && self.kind_of(&nick) == BufferKind::Direct {
                    self.say(&other, &text, MessageKind::Text, None);
                }
            }
            Input::Nick(nick) => self.send(&Message::new("NICK", [nick])),
            Input::Topic(text) if in_channel => self.send(&Message::new("TOPIC", [name, text])),
            Input::Invite(nick) if in_channel => self.send(&Message::new("INVITE", [nick, name])),
            Input::Mode(modes) if in_channel => {
                self.send(&Message::new("MODE", std::iter::once(name).chain(modes)));
            }
            Input::Away(reason) => self.set_away(&reason),
            Input::Whois(nick) => self.question(Question::Person { nick }),
            Input::Ignore { nick: Some(nick), on } => {
                self.question(Question::Ignore { nick, account: None, on });
            }
            Input::Ignore { nick: None, .. } => self.show_pane("ignored", String::new()),
            Input::List(text) => self.show_pane("channels", text),
            Input::Channel if in_channel => self.show_pane("channel", String::new()),
            Input::Help => self.show_pane("help", String::new()),
            Input::Raw(line) => match Message::parse(line.as_bytes()) {
                Ok(message) if self.may_send_raw(&message) => {
                    self.send(&Message { source: None, ..message });
                }
                Ok(_) => {
                    self.tell(Notice::NotEncrypted { code: "raw", who: String::new() });
                    return false;
                }
                Err(error) => {
                    self.changes.notices.push(Notice::Refused(error.to_string()));
                    return false;
                }
            },
            _ => return false,
        }
        true
    }

    fn show_pane(&mut self, what: &'static str, text: String) {
        self.tell(Notice::Show { what, text });
    }

    /// Takes a conversation off the list, and leaves the channel.
    pub fn close(&mut self, key: &str, reason: &str) {
        let Some(buffer) = self.buffers.get(key).filter(|b| b.kind != BufferKind::Server) else { return };
        let (kind, name) = (buffer.kind, buffer.name.clone());
        if buffer.joined {
            let reason = (!reason.is_empty()).then(|| reason.to_owned());
            self.send(&Message::new("PART", std::iter::once(name.clone()).chain(reason)));
        }
        if kind == BufferKind::Direct {
            self.monitor('-', &[name]);
        }
        self.buffers.remove(key);
        self.typing.remove(key);
        self.changes.buffers = true;
        self.changes.store.push(StoreOp::Forget { key: key.to_owned() });
    }

    /// The most bytes of text in one line to a target.
    fn room(&self, target: &str) -> usize {
        let taken = SOURCE_ROOM + self.nick.len() + " PRIVMSG  :\r\n".len() + target.len();
        MAX_BODY.saturating_sub(taken).max(64)
    }

    /// Keeps a message until there is a connection.
    pub(super) fn queue(
        &mut self,
        key: &str,
        text: &str,
        kind: MessageKind,
        reply_to: Option<&str>,
        voice: Option<String>,
    ) -> bool {
        let text = text.trim_end();
        if text.is_empty() || self.buffers.get(key).is_none_or(|b| b.kind == BufferKind::Server) {
            return false;
        }
        let message = ChatMessage {
            id: self.next_id(),
            time: time::now(),
            nick: self.nick.clone(),
            kind,
            text: text.to_owned(),
            reply_to: reply_to.map(str::to_owned),
            voice,
            own: true,
            delivery: Delivery::Queued,
            ..ChatMessage::default()
        };
        if let Some(buffer) = self.buffers.get_mut(key) {
            buffer.insert(message);
        }
        self.changes.messages.insert(key.to_owned());
        true
    }

    /// Sends what waited for a connection.
    pub(super) fn send_queued(&mut self, key: &str) {
        let Some(buffer) = self.buffers.get(key) else { return };
        let waiting: Vec<(i64, i64)> = buffer
            .messages
            .iter()
            .filter(|m| m.delivery == Delivery::Queued)
            .map(|m| (m.id, m.time))
            .collect();
        for (id, time) in waiting {
            if time::now() - time > STALE {
                self.set_delivery(key, id, Delivery::Unsealed { code: "late", who: String::new() });
            } else {
                self.retry(key, id);
            }
        }
    }

    fn say(&mut self, key: &str, text: &str, kind: MessageKind, reply_to: Option<&str>) {
        let text = text.replace("\r\n", "\n").replace(['\r', '\0'], "");
        let text = text.trim_end();
        if !text.trim().is_empty() && self.buffers.contains_key(key) {
            self.typing_sent.remove(key);
            let (text, reply) = (text.to_owned(), reply_to.map(str::to_owned));
            self.deliver(key, What::Say { text, kind, reply, voice: None, file: false });
        }
    }

    pub(super) fn say_plain(&mut self, key: &str, text: &str, kind: MessageKind, reply_to: Option<&str>) {
        let Some(target) = self.buffers.get(key).map(|b| b.name.clone()) else { return };
        let room = self.room(&target);
        let caps = &self.link.caps;
        let long = text.contains('\n') || text.len() > room;
        if long && kind == MessageKind::Text && caps.has("draft/multiline") {
            let max_bytes = caps.number("draft/multiline", "max-bytes").unwrap_or(4096);
            let max_lines = caps.number("draft/multiline", "max-lines").unwrap_or(24);
            for (index, part) in parts(text, room, max_bytes, max_lines).into_iter().enumerate() {
                let reply_to = reply_to.filter(|_| index == 0);
                self.send_multiline(key, &target, &part, reply_to);
            }
            return;
        }
        // `\x01ACTION ` and `\x01` take room as well.
        let room = if kind == MessageKind::Action { room - 9 } else { room };
        let lines = text.lines().filter(|line| !line.trim().is_empty());
        for (index, line) in lines.flat_map(|line| split_text(line, room)).enumerate() {
            let reply_to = reply_to.filter(|_| index == 0);
            let wire =
                if kind == MessageKind::Action { format!("\x01ACTION {line}\x01") } else { line.to_owned() };
            let message = Message {
                tags: self.reply_tags(reply_to),
                ..Message::new("PRIVMSG", [target.clone(), wire])
            };
            self.add_own(key, line, kind, reply_to, message);
        }
    }

    /// Where files can be uploaded to, if this person may do that.
    #[must_use]
    pub fn file_host(&self) -> Option<&str> {
        self.link.isupport.get("soju.im/FILEHOST").filter(|_| self.phase == Phase::Online)
    }

    /// The address of the picture of the network.
    #[must_use]
    pub fn icon(&self) -> Option<&str> {
        let icon = self.link.isupport.get("draft/ICON")?;
        (icon.len() <= 1024 && icon.starts_with("https://")).then_some(icon)
    }

    /// Sends the link to a file that was uploaded.
    pub fn send_file(&mut self, key: &str, link: &str, voice: Option<String>) {
        if self.phase == Phase::Online {
            let text = link.to_owned();
            self.deliver(key, What::Say { text, kind: MessageKind::Text, reply: None, voice, file: true });
        } else {
            self.queue(key, link, MessageKind::Text, None, voice);
        }
    }

    pub(super) fn say_file(&mut self, key: &str, link: &str, voice: Option<String>) {
        let Some(target) = self.buffers.get(key).map(|b| b.name.clone()) else { return };
        let mut message = Message::new("PRIVMSG", [target.as_str(), link]);
        let voice = voice.filter(|_| self.link.caps.has("message-tags"));
        if let Some(voice) = &voice {
            message = message.with_tag(super::receive::VOICE, voice.clone());
        }
        let id = self.show_own(key, link, MessageKind::Text, None, voice, false);
        self.send_labelled(key, id, message);
    }

    fn set_delivery(&mut self, key: &str, id: i64, delivery: Delivery) {
        let found = self.buffers.get_mut(key).and_then(|b| b.messages.iter_mut().find(|m| m.id == id));
        if let Some(message) = found {
            Arc::make_mut(message).delivery = delivery;
            self.changes.messages.insert(key.to_owned());
        }
    }

    fn reply_tags(&self, reply_to: Option<&str>) -> Vec<(String, String)> {
        match reply_to {
            // The ratified tag, and the draft for clients that know only it.
            Some(msgid) if self.link.caps.has("message-tags") => {
                ["+reply", "+draft/reply"].iter().map(|tag| ((*tag).to_owned(), msgid.to_owned())).collect()
            }
            _ => Vec::new(),
        }
    }

    /// Shows an own message and sends the line it starts with.
    fn add_own(&mut self, key: &str, text: &str, kind: MessageKind, reply_to: Option<&str>, first: Message) {
        let id = self.show_own(key, text, kind, reply_to, None, false);
        self.send_labelled(key, id, first);
    }

    /// Sends a line whose echo confirms the message `id`.
    pub(super) fn send_labelled(&mut self, key: &str, id: i64, mut message: Message) {
        let caps = &self.link.caps;
        if caps.has("echo-message") && caps.has("labeled-response") {
            self.link.labels += 1;
            let label = format!("f{}", self.link.labels);
            self.link.pending.insert(label.clone(), (key.to_owned(), id));
            message = message.with_tag("label", label);
        }
        self.send(&message);
    }

    /// Shows an own message and returns its id.
    pub(super) fn show_own(
        &mut self,
        key: &str,
        text: &str,
        kind: MessageKind,
        reply_to: Option<&str>,
        voice: Option<String>,
        sealed: bool,
    ) -> i64 {
        let confirms = self.link.caps.has("echo-message");
        let id = self.next_id();
        let message = ChatMessage {
            id,
            time: time::now().max(self.buffers.get(key).map_or(0, super::Buffer::newest)),
            nick: self.nick.clone(),
            account: self.account.clone(),
            kind,
            text: text.to_owned(),
            reply_to: reply_to.map(str::to_owned),
            voice,
            sealed: sealed.then(|| Arc::new(Sealed { seal: Seal::Verified, value: String::new() })),
            own: true,
            delivery: if confirms { Delivery::Sending } else { Delivery::Sent },
            ..ChatMessage::default()
        };
        if !confirms {
            let op = StoreOp::Save { key: key.to_owned(), message: Arc::new(message.clone()) };
            self.changes.store.push(op);
        }
        if let Some(buffer) = self.buffers.get_mut(key) {
            buffer.insert(message);
            self.changes.messages.insert(key.to_owned());
        }
        id
    }

    fn send_multiline(&mut self, key: &str, target: &str, text: &str, reply_to: Option<&str>) {
        let room = self.room(target);
        let reference = format!("m{}", self.next_id());
        let mut open =
            Message::new("BATCH", [format!("+{reference}"), "draft/multiline".into(), target.to_owned()]);
        open.tags = self.reply_tags(reply_to);
        self.add_own(key, text, MessageKind::Text, reply_to, open);
        let cost =
            self.link.isupport.get("ferrix.chat/MULTILINE-COST").and_then(|c| c.parse().ok()).unwrap_or(1.0);
        for line in text.split('\n') {
            for (index, piece) in split_text(line, room).into_iter().enumerate() {
                let mut message =
                    Message::new("PRIVMSG", [target, piece]).with_tag("batch", reference.clone());
                if index > 0 {
                    message = message.with_tag("draft/multiline-concat", "");
                }
                self.send_with_cost(&message, cost);
            }
        }
        self.send(&Message::new("BATCH", [format!("-{reference}")]));
    }

    /// Sends a message again that was not confirmed. Only on request: it may
    /// have arrived. Without a connection, it waits for one.
    pub fn retry(&mut self, key: &str, id: i64) {
        if self.phase != Phase::Online {
            if let Some(message) = self.discard(key, id) {
                self.queue(
                    key,
                    &message.text,
                    message.kind,
                    message.reply_to.as_deref(),
                    message.voice.clone(),
                );
            }
            return;
        }
        if let Some(message) = self.discard(key, id) {
            if message.voice.is_some() {
                self.send_file(key, &message.text, message.voice.clone());
            } else {
                self.say(key, &message.text, message.kind, message.reply_to.as_deref());
            }
        }
    }

    /// Takes an own message away that the server never confirmed.
    pub fn discard(&mut self, key: &str, id: i64) -> Option<Arc<ChatMessage>> {
        let buffer = self.buffers.get_mut(key)?;
        let at = buffer.messages.iter().position(|m| m.id == id && m.delivery.is_lost())?;
        self.changes.messages.insert(key.to_owned());
        Some(buffer.messages.remove(at))
    }

    /// Adds or takes back a reaction.
    pub fn react(&mut self, key: &str, msgid: &str, emoji: &str, on: bool) {
        if self.phase != Phase::Online
            || !self.link.caps.has("message-tags")
            || !self.buffers.contains_key(key)
        {
            return;
        }
        self.deliver(key, What::React { msgid: msgid.to_owned(), emoji: emoji.to_owned(), on });
    }

    pub(super) fn react_plain(&mut self, key: &str, msgid: &str, emoji: &str, on: bool) {
        let Some(target) = self.buffers.get(key).map(|b| b.name.clone()) else { return };
        let tag = if on { "+draft/react" } else { "+draft/unreact" };
        let message = Message { tags: self.reply_tags(Some(msgid)), ..Message::new("TAGMSG", [target]) };
        self.send(&message.with_tag(tag, emoji));
        // The echo says the same once more, which changes nothing.
        if !self.link.caps.has("echo-message") {
            let nick = self.nick.clone();
            if let Some(message) = self.buffers.get_mut(key).and_then(|b| b.find_mut(msgid)) {
                if on {
                    message.react(emoji, &nick)
                } else {
                    message.unreact(emoji, &nick)
                };
                self.changes.messages.insert(key.to_owned());
            }
        }
    }

    /// Asks the server to delete a message. It disappears once the server says
    /// that it did.
    pub fn redact(&mut self, key: &str, msgid: &str) {
        if let Some(buffer) = self.buffers.get(key)
            && self.phase == Phase::Online
            && self.link.caps.has("draft/message-redaction")
        {
            self.send(&Message::new("REDACT", [buffer.name.clone(), msgid.to_owned()]));
        }
    }

    /// Tells the others whether somebody is writing.
    pub fn set_typing(&mut self, key: &str, active: bool) {
        let Some(buffer) = self.buffers.get(key) else { return };
        let can = self.options.typing
            && self.phase == Phase::Online
            && self.link.caps.has("message-tags")
            && (buffer.joined || buffer.kind == BufferKind::Direct);
        let now = time::now();
        let last = self.typing_sent.get(key).copied();
        // "Done" is only news after "active".
        let due = if active { last.is_none_or(|t| now - t >= TYPING_EVERY) } else { last.is_some() };
        if !can || !due {
            return;
        }
        let name = buffer.name.clone();
        if active {
            self.typing_sent.insert(key.to_owned(), now);
        } else {
            self.typing_sent.remove(key);
        }
        let state = if active { "active" } else { "done" };
        self.send(&Message::new("TAGMSG", [name]).with_tag("+typing", state));
    }
}

/// Divides a text so that each part fits into one multiline batch. `room` is
/// the length of one line on the wire.
fn parts(text: &str, room: usize, max_bytes: usize, max_lines: usize) -> Vec<String> {
    let (max_bytes, max_lines) = (max_bytes.max(room), max_lines.max(1));
    let mut parts: Vec<String> = Vec::new();
    let (mut bytes, mut lines) = (0, 0);
    for line in text.split('\n') {
        for (index, piece) in split_text(line, room).into_iter().enumerate() {
            // Each line feed counts as a byte.
            let size = piece.len() + 1;
            let full = bytes + size > max_bytes || lines + 1 > max_lines;
            match parts.last_mut() {
                Some(part) if !full => {
                    if index == 0 {
                        part.push('\n');
                    }
                    part.push_str(piece);
                    bytes += size;
                    lines += 1;
                }
                _ => {
                    parts.push(piece.to_owned());
                    (bytes, lines) = (size, 1);
                }
            }
        }
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::parts;

    #[test]
    fn long_texts_become_several_batches() {
        let text = (0..250).map(|i| format!("line {i}")).collect::<Vec<_>>().join("\n");
        let done = parts(&text, 400, 4096, 100);
        assert_eq!(done.len(), 3);
        assert_eq!(done.join("\n"), text);
        assert!(done.iter().all(|p| p.len() < 4096 && p.lines().count() <= 100));
        // One long line is cut, and no line feed is added.
        assert_eq!(parts(&"x".repeat(1000), 400, 4096, 100), ["x".repeat(1000)]);
    }
}
