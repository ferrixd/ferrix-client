//! The bots that are around, calls of their commands, and their work.

use std::collections::{BTreeMap, VecDeque};

use ferrix_irc::{Message, format};
use ferrix_storage::{ChatMessage, EventKind, MessageKind};
use serde_json::json;

use super::{BufferKind, Notice, Phase, Session};
use crate::answer::Answer;
use crate::bots::{self, Bot, Call, Context, News, Offer, Workflow};

const QUERY: &str = "+draft/bot-cmds-query";
const LIST: &str = "+draft/bot-cmds";
const CHANGED: &str = "+draft/bot-cmds-changed";
pub(super) const CALL: &str = "+draft/bot-cmd";
const STEPS: &str = "+draft/bot-tools";
/// What the server itself says about a bot.
const INFO: &str = "obby.world/bot-info";
const NAMES: &str = "draft/bot-cmds";

const MAX_BOTS: usize = 200;
const MAX_CALLS: usize = 200;
const MAX_WORKFLOWS: usize = 100;
/// What is known for this long is asked for again.
const FRESH: i64 = 24 * 60 * 60 * 1000;
/// A bot that says nothing for so long does not work any more.
const SILENT: i64 = 10 * 60 * 1000;
/// The most bytes a server takes as input for a bot.
const MAX_INPUT: usize = 1000;

#[derive(Debug, Default)]
pub(super) struct Bots {
    known: BTreeMap<String, Bot>,
    /// When a bot or a channel was asked.
    asked: BTreeMap<String, i64>,
    /// Own calls: the id of the message, and the conversation.
    calls: VecDeque<(String, String)>,
    workflows: VecDeque<Workflow>,
    made: u64,
}

impl Bots {
    pub(super) fn is_bot(&self, folded: &str) -> bool {
        self.known.contains_key(folded)
    }
}

impl Session {
    fn bots_on(&self) -> bool {
        let caps = ["message-tags", "batch", "echo-message", "draft/bot-cmds"];
        self.phase == Phase::Online && caps.iter().all(|cap| self.link.caps.has(cap))
    }

    /// Whether what is written there may be read by the server. In a channel
    /// for encrypted messages, a command would tell what is talked about.
    pub(super) fn may_write_readable(&self, key: &str) -> bool {
        self.buffers.get(key).is_none_or(|buffer| !buffer.modes.contains_key("E"))
    }

    /// The person starts to type a command: asks which there are.
    pub fn want_commands(&mut self, key: &str, now: i64) {
        if let Some(buffer) = self.buffers.get(key).filter(|b| b.kind != BufferKind::Server) {
            let name = buffer.name.clone();
            self.ask_bot(&name, now);
        }
    }

    fn ask_bot(&mut self, target: &str, now: i64) {
        let key = self.fold(target);
        let fresh = self.bots.asked.get(&key).is_some_and(|at| now - at < FRESH);
        if self.bots_on() && !fresh && self.may_write_readable(&key) {
            self.bots.asked.insert(key, now);
            self.send(&Message::new("TAGMSG", [target]).with_tag(QUERY, ""));
        }
    }

    /// The commands that can be used in a conversation.
    #[must_use]
    pub fn offers(&self, key: &str) -> Vec<Offer> {
        let Some(buffer) = self.buffers.get(key) else { return Vec::new() };
        let here = |folded: &str| match buffer.kind {
            BufferKind::Channel => buffer.members.contains_key(folded),
            BufferKind::Direct => folded == key,
            BufferKind::Server => false,
        };
        let bots = self.bots.known.iter().filter(|(folded, _)| here(folded)).map(|(_, bot)| bot);
        bots::offers(bots, buffer.kind == BufferKind::Channel)
    }

    /// Calls a command of a bot.
    pub fn call_bot(&mut self, key: &str, call: Call) {
        let Some(name) = self.buffers.get(key).map(|b| b.name.clone()) else { return };
        if !self.bots_on() || !self.may_write_readable(key) {
            return;
        }
        let mut value = json!({ "name": call.name, "options": call.options });
        let target = match call.context {
            Context::Public => {
                value["bot"] = json!(call.bot);
                name
            }
            Context::Private => {
                value["channel"] = json!(name);
                call.bot
            }
            Context::Pm => call.bot,
        };
        self.send(&Message::new("TAGMSG", [target]).with_tag(CALL, bots::encode(&value)));
    }

    /// A `TAGMSG` about commands that is not a call. Says whether it was one.
    pub(super) fn on_bot_tags(&mut self, message: &Message, now: i64) -> bool {
        let nick = message.nick().to_owned();
        let has = |tag: &str| message.tag(tag).is_some();
        if has(INFO) || has(NAMES) {
            let info = bots::decode(message.tag(INFO).unwrap_or_default());
            let removed =
                info.as_ref().and_then(|info| info.get("event")).is_some_and(|event| event == "remove");
            if removed {
                self.forget_bot(&nick);
            } else if let Some(commands) = info.as_ref().and_then(bots::read_commands) {
                self.learn_bot(&nick, commands);
            } else if !self.bots.asked.is_empty() {
                // The server leaves out what is too long.
                self.ask_bot(&nick, now);
            }
            return true;
        }
        if let Some(list) = message.tag(LIST) {
            if let Some(commands) = bots::decode(list).as_ref().and_then(bots::read_commands) {
                self.learn_bot(&nick, commands);
            }
            return true;
        }
        if has(CHANGED) {
            let place = self.fold(message.param(0));
            let used = self.bots.is_bot(&self.fold(&nick)) || self.bots.asked.contains_key(&place);
            self.forget_bot(&nick);
            if used {
                self.ask_bot(&nick, now);
            }
            return true;
        }
        has(QUERY)
    }

    /// A list that came in several messages.
    pub(super) fn on_bot_list(&mut self, messages: &[Message]) {
        let Some(first) = messages.first() else { return };
        let list: String = messages.iter().filter_map(|m| m.tag(LIST)).collect();
        if let Some(commands) = bots::decode(&list).as_ref().and_then(bots::read_commands) {
            self.learn_bot(first.nick(), commands);
        }
    }

    fn learn_bot(&mut self, nick: &str, commands: Vec<bots::BotCommand>) {
        let folded = self.fold(nick);
        if nick.is_empty() || self.is_me(nick) {
            return;
        }
        if commands.is_empty() {
            self.bots.known.remove(&folded);
        } else if self.bots.known.len() < MAX_BOTS || self.bots.is_bot(&folded) {
            self.bots.known.insert(folded, Bot { nick: nick.to_owned(), commands });
        }
        self.changes.bots = true;
    }

    /// A bot is gone, or somebody else has its name now.
    pub(super) fn forget_bot(&mut self, nick: &str) {
        let folded = self.fold(nick);
        self.bots.asked.remove(&folded);
        if self.bots.known.remove(&folded).is_some() {
            self.changes.bots = true;
        }
        self.quiet_workflows(|workflow, fold| fold(&workflow.nick) == folded);
    }

    pub(super) fn rename_bot(&mut self, from: &str, to: &str) {
        let (from, folded) = (self.fold(from), self.fold(to));
        if let Some(bot) = self.bots.known.remove(&from) {
            self.bots.known.insert(folded, Bot { nick: to.to_owned(), ..bot });
            self.changes.bots = true;
        }
        let mapping = self.link.isupport.casemapping();
        for workflow in self.bots.workflows.iter_mut().filter(|w| mapping.fold(&w.nick) == from) {
            to.clone_into(&mut workflow.nick);
            self.changes.bots = true;
        }
    }

    /// The connection is gone, and with it who was there.
    pub(super) fn reset_bots(&mut self) {
        self.bots.asked.clear();
        self.bots.known.clear();
        self.quiet_workflows(|_, _| true);
        self.changes.bots = true;
    }

    // --- calls ---

    /// The conversation an own call was made in.
    pub(super) fn place_of_call(&self, msgid: Option<&str>) -> Option<String> {
        let msgid = msgid?;
        self.bots.calls.iter().find(|(id, _)| id == msgid).map(|(_, place)| place.clone())
    }

    /// A call of a command, by anybody: a line like the one that was typed.
    pub(super) fn on_call(&mut self, message: &Message, value: &str, at: i64) {
        let Some((text, channel)) = bots::describe_call(value) else { return };
        let own = self.is_me(message.nick());
        let aside = channel.map(|name| self.fold(&name)).filter(|key| own && self.buffers.contains_key(key));
        let key = aside.clone().unwrap_or_else(|| self.target_key(message, message.param(0)));
        if !self.buffers.contains_key(&key) {
            return;
        }
        let Some(mut chat) = self.chat_message(message, at) else { return };
        (chat.kind, chat.text, chat.aside) = (MessageKind::Call, text, aside.is_some());
        if let Some(msgid) = chat.msgid.clone().filter(|_| own) {
            self.bots.calls.push_back((msgid, key.clone()));
            if self.bots.calls.len() > MAX_CALLS {
                self.bots.calls.pop_front();
            }
        }
        self.add_message(&key, chat);
    }

    // --- steps ---

    /// The workflows in a conversation.
    #[must_use]
    pub fn workflows(&self, key: &str) -> Vec<Workflow> {
        self.bots.workflows.iter().filter(|workflow| workflow.place == key).cloned().collect()
    }

    /// Takes what a message says about the work of a bot.
    pub(super) fn on_steps(&mut self, message: &Message, now: i64) {
        let Some(news) = message.tag(STEPS).and_then(bots::read_news) else { return };
        let nick = format::clean(message.nick());
        let folded = self.fold(&nick);
        let target = self.target_key(message, message.param(0));
        // Told to me alone, it belongs where I called the bot.
        let place = match &news {
            News::Workflow { trigger, .. } => self.place_of_call(Some(trigger)).unwrap_or(target),
            News::Step { .. } => target,
        };
        let mapping = self.link.isupport.casemapping();
        let (News::Workflow { id, .. } | News::Step { workflow: id, .. }) = &news;
        let found = self.bots.workflows.iter().position(|w| {
            w.id == *id
                && mapping.fold(&w.nick) == folded
                && (w.place == place || self.is_me(message.param(0)))
        });
        match (news, found) {
            (News::Workflow { state, name, by, .. }, Some(at)) => {
                let workflow = &mut self.bots.workflows[at];
                // What is over stays so, but for one that was only silent.
                if workflow.is_over() && workflow.state != "silent" {
                    return;
                }
                (workflow.state, workflow.heard) = (state, now);
                for (field, text) in [(&mut workflow.name, name), (&mut workflow.by, by)] {
                    if !text.is_empty() {
                        *field = text;
                    }
                }
            }
            (News::Workflow { id, state, name, trigger, interactive, .. }, None) => {
                if matches!(state.as_str(), "complete" | "failed" | "cancelled")
                    || !self.buffers.contains_key(&place)
                {
                    return;
                }
                self.bots.made += 1;
                let made = self.bots.made;
                let known = self.buffers.get(&place).is_some_and(|b| b.position(&trigger).is_some());
                let trigger = if known { trigger } else { self.line_for_workflow(&place, &nick, made, now) };
                self.bots.workflows.push_back(Workflow {
                    key: made,
                    id,
                    nick,
                    trigger,
                    name,
                    state,
                    interactive,
                    steps: Vec::new(),
                    by: String::new(),
                    place,
                    heard: now,
                });
                if self.bots.workflows.len() > MAX_WORKFLOWS {
                    self.bots.workflows.pop_front();
                }
            }
            (News::Step { raw, .. }, Some(at)) => {
                let workflow = &mut self.bots.workflows[at];
                if workflow.is_over() && workflow.state != "silent" {
                    return;
                }
                if workflow.state == "silent" {
                    workflow.state = "running".into();
                }
                workflow.heard = now;
                bots::apply_step(workflow, &raw);
            }
            (News::Step { .. }, None) => return,
        }
        self.changes.bots = true;
    }

    /// Stands for the message that started a workflow, when that is not there.
    fn line_for_workflow(&mut self, place: &str, nick: &str, made: u64, at: i64) -> String {
        let msgid = format!("workflow:{made}");
        let message = ChatMessage {
            id: self.next_id(),
            msgid: Some(msgid.clone()),
            time: at,
            nick: nick.to_owned(),
            kind: MessageKind::Event(EventKind::Work),
            ..ChatMessage::default()
        };
        if let Some(buffer) = self.buffers.get_mut(place) {
            buffer.insert(message);
            self.changes.messages.insert(place.to_owned());
        }
        msgid
    }

    fn quiet_workflows(&mut self, which: impl Fn(&Workflow, &dyn Fn(&str) -> String) -> bool) {
        let mapping = self.link.isupport.casemapping();
        for workflow in self.bots.workflows.iter_mut().filter(|w| !w.is_over()) {
            if which(workflow, &|name| mapping.fold(name)) {
                workflow.state = "silent".into();
                self.changes.bots = true;
            }
        }
    }

    pub(super) fn bots_tick(&mut self, now: i64) {
        self.quiet_workflows(|workflow, _| now - workflow.heard > SILENT);
    }

    /// Tells a bot what to do with its work, or with a step of it: `cancel`,
    /// `approve`, `reject` or `input`.
    pub fn tell_bot(&mut self, workflow: u64, action: &str, step: Option<&str>, text: Option<&str>) {
        let Some(workflow) = self.bots.workflows.iter().find(|w| w.key == workflow && !w.is_over()) else {
            return;
        };
        if !matches!(action, "cancel" | "approve" | "reject" | "input")
            || text.is_some_and(|text| text.len() > MAX_INPUT)
        {
            return;
        }
        let mut value = json!({ "msg": "action", "action": action, "target": step.unwrap_or(&workflow.id) });
        if let Some(text) = text {
            value["content"] = json!(text);
        }
        let message = Message::new("TAGMSG", [workflow.nick.clone()]).with_tag(STEPS, bots::encode(&value));
        self.send(&message);
    }

    // --- bots of channels ---

    /// `NOTE CHANNEL BOT_…`. Says whether it was one.
    pub(super) fn on_bot_note(&mut self, message: &Message, at: i64) -> bool {
        let code = message.param(1);
        if message.param(0) != "CHANNEL" || !code.starts_with("BOT_") || code == "BOT_END" {
            return message.param(0) == "CHANNEL" && code == "BOT_END";
        }
        let channel = message.param(2).to_owned();
        let key = self.fold(&channel);
        let nick = format::clean(message.param(3));
        let by = Some(message.param(4)).filter(|by| code == "BOT_REQUESTED" && *by != "*").unwrap_or("");
        let text = format::to_plain(message.last());
        let text = if code == "BOT_REQUESTED" && message.params.len() < 6 { String::new() } else { text };
        let place = if self.buffers.contains_key(&key) { key.as_str() } else { super::SERVER };
        self.event(place, EventKind::Info, &nick, message.last(), at);
        self.tell(Notice::Bot {
            code: code.trim_start_matches("BOT_").to_lowercase(),
            channel: channel.clone(),
            nick,
            by: format::clean(by),
            text,
        });
        self.answer(Answer::BotsChanged { channel });
        if self.looked_at.as_deref() == Some(key.as_str()) {
            self.act(&key, crate::answer::Act::Look);
        }
        true
    }
}
