//! What an operator does to a channel and to the people in it.

use std::collections::{BTreeMap, BTreeSet};

use ferrix_irc::isupport::ModeKind;
use ferrix_irc::{Message, format, time};

use super::ask::Asked;
use super::{BufferKind, Notice, Phase, Session, StoreOp};
use crate::answer::{Act, Answer, Ban, BotVerb, ChannelBot, ChannelInfo, ListedChannel, ModeChange, Switch};

/// With more channels than this, the server searches them.
pub(super) const LIST_MAX: usize = 1000;
/// On such a network, only channels with more people than this come up without
/// a search.
const POPULAR: usize = 10;
/// The most channels that are shown at once.
const LIST_SHOWN: usize = 200;

/// A mute is a ban with this before it, and one that ends by itself has the
/// minutes, or in the list the end, before it (`EXTBAN` of ferrixd).
const MUTE: &str = "~m:";
const TIMED: &str = "~t:";

/// The switches ferrixd had before modes had names, in the order to show them.
const SWITCHES: &[(char, &str)] = &[
    ('i', "inviteonly"),
    ('m', "moderated"),
    ('M', "obsidianirc/regonlyspeak"),
    ('n', "noextmsg"),
    ('t', "topiclock"),
    ('s', "secret"),
    ('p', "private"),
    ('C', "noctcp"),
    ('c', "obsidianirc/nocolor"),
    ('E', "ferrix.chat/encrypted"),
    ('W', "ferrix.chat/nolinkpreviews"),
];
/// Only for operators of the server, or for very few channels.
const HIDDEN: &[&str] = &["ferrix.chat/quiet", "ferrix.chat/anonymous"];

/// Whom to keep out, or to let in again.
#[derive(Debug, Clone)]
pub(super) struct BanPlan {
    key: String,
    who: String,
    mute: bool,
    minutes: Option<u32>,
    kick: bool,
}

/// A mode as `draft/named-modes` describes it.
#[derive(Debug, Clone)]
pub(super) struct NamedMode {
    /// 1 list, 2 and 3 with a parameter, 4 switch, 5 rank.
    kind: u8,
    letter: Option<char>,
}

/// Reads `[*] <type>:<name>[=[<symbol>]<letter>] …`.
pub(super) fn learn_names(names: &mut BTreeMap<String, NamedMode>, message: &Message) {
    for item in message.params.iter().skip(1).flat_map(|param| param.split(' ')) {
        let Some((kind, rest)) = item.split_once(':') else { continue };
        let (name, letter) = rest.split_once('=').unwrap_or((rest, ""));
        if let Ok(kind @ 1..=5) = kind.parse::<u8>()
            && !name.is_empty()
            && names.len() < 200
        {
            names.insert(name.to_owned(), NamedMode { kind, letter: letter.chars().last() });
        }
    }
}

/// A mask as the server lists it.
fn full_mask(mask: &str) -> String {
    if mask.starts_with('~') {
        mask.to_owned()
    } else if mask.contains('!') {
        if mask.contains('@') { mask.to_owned() } else { format!("{mask}@*") }
    } else if mask.contains('@') {
        format!("*!{mask}")
    } else if mask.contains(['.', ':', '/']) {
        // No nickname has these.
        format!("*!*@{mask}")
    } else {
        format!("{mask}!*@*")
    }
}

fn is_mask(text: &str) -> bool {
    text.contains(['!', '@', '*', '?', '~', '.', ':', '/'])
}

/// The host in an answer to `USERHOST`, such as `nick*=+user@host`.
fn host_of(answer: &[Message]) -> Option<String> {
    let text = answer.iter().find(|m| m.command == "302")?.last();
    let (_, host) = text.split_whitespace().next()?.split_once('=')?.1.split_once('@')?;
    Some(host.to_owned()).filter(|host| !host.is_empty())
}

pub(super) fn read_bans(answer: &[Message]) -> Vec<Ban> {
    let bans = answer.iter().filter(|m| m.command == "367").map(|message| {
        let mask = message.param(2);
        let (mut until, mut who) = (0, mask);
        if let Some(rest) = mask.strip_prefix(TIMED)
            && let Some((end, rest)) = rest.split_at_checked(20)
            && let (Some(end), Some(rest)) = (time::parse(end), rest.strip_prefix(':'))
        {
            (until, who) = (end, rest);
        }
        let silent = who.strip_prefix(MUTE);
        let by = message.param(3);
        Ban {
            mask: mask.to_owned(),
            who: format::clean(silent.unwrap_or(who)),
            mute: silent.is_some(),
            by: format::clean(by.split('!').next().unwrap_or(by)),
            at: message.param(4).parse::<i64>().unwrap_or(0).saturating_mul(1000),
            until,
        }
    });
    let mut bans: Vec<_> = bans.collect();
    bans.sort_by_key(|ban| std::cmp::Reverse(ban.at));
    bans
}

pub(super) fn read_bots(answer: &[Message]) -> Vec<ChannelBot> {
    let mut bots = Vec::new();
    for message in answer.iter().filter(|m| m.command == "NOTE" && m.param(0) == "CHANNEL") {
        let state = message.param(4).to_ascii_lowercase();
        let known = matches!(state.as_str(), "present" | "offered" | "requested" | "denied");
        if message.param(1) == "BOT" && known && !message.param(3).is_empty() {
            let by = if message.params.len() > 6 { message.param(5) } else { "" };
            let text = if message.params.len() > 5 { message.last() } else { "" };
            bots.push(ChannelBot {
                nick: format::clean(message.param(3)),
                state,
                by: format::clean(by),
                text: format::to_plain(text),
            });
        }
    }
    bots.sort_by_key(|bot| (bot.state != "requested", bot.nick.to_lowercase()));
    bots
}

impl Session {
    /// Does something in a channel.
    pub fn act(&mut self, key: &str, act: Act) {
        if self.phase != Phase::Online {
            return;
        }
        let Some(buffer) = self.buffers.get(key).filter(|b| b.kind == BufferKind::Channel) else { return };
        let name = buffer.name.clone();
        // Somebody else may have the nickname since the person looked.
        if let Act::Kick { nick, member: Some(id), .. } | Act::Ban { who: nick, member: Some(id), .. } = &act
            && !self.is_still(key, nick, *id)
        {
            self.tell(Notice::SomebodyElse { nick: nick.clone() });
            return;
        }
        if let Act::Rank { nicks, member: Some(id), .. } = &act
            && let Some(nick) = nicks.first()
            && !self.is_still(key, nick, *id)
        {
            self.tell(Notice::SomebodyElse { nick: nick.clone() });
            return;
        }
        match act {
            Act::Look => self.look_at_channel(key),
            Act::Change { topic, modes } => self.change_channel(key, topic, modes),
            Act::Kick { nick, reason, .. } => {
                let reason = (!reason.is_empty()).then_some(reason);
                self.send(&Message::new("KICK", [name, nick].into_iter().chain(reason)));
            }
            Act::Ban { who, mute, minutes, kick, .. } => {
                if minutes.is_some() && !self.bans_can_end() {
                    // Better none than one nobody expects to stay.
                    self.tell(Notice::BanCannotEnd);
                    return;
                }
                let plan = BanPlan { key: key.to_owned(), who, mute, minutes, kick };
                self.find_address(plan, Asked::BanWhom);
            }
            Act::Unban { who, mute } => {
                let plan = BanPlan { key: key.to_owned(), who, mute, minutes: None, kick: false };
                self.find_address(plan, Asked::UnbanWhom);
            }
            Act::Lift { mask } => {
                self.send_mode(&name, '-', 'b', &[mask]);
                self.ask_bans(key);
            }
            Act::Rank { nicks, mode, on, .. } => {
                self.send_mode(&name, if on { '+' } else { '-' }, mode, &nicks);
            }
            Act::Invite { nick } => self.send(&Message::new("INVITE", [nick, name])),
            Act::Bot { verb, nick, text } => {
                let verb = match verb {
                    BotVerb::Add => "ADD",
                    BotVerb::Del => "DEL",
                    BotVerb::Ask => "ASK",
                    BotVerb::Deny => "DENY",
                };
                let text = (!text.is_empty()).then_some(text);
                let params = [name, "BOT".into(), verb.into(), nick];
                self.send(&Message::new("CHANNEL", params.into_iter().chain(text)));
            }
        }
    }

    fn is_still(&self, key: &str, nick: &str, id: i64) -> bool {
        let folded = self.fold(nick);
        self.buffers.get(key).and_then(|b| b.members.get(&folded)).is_some_and(|member| member.id == id)
    }

    fn extbans(&self) -> &str {
        self.link
            .isupport
            .get("EXTBAN")
            .and_then(|value| value.split_once(','))
            .map_or("", |(_, kinds)| kinds)
    }

    fn bans_can_end(&self) -> bool {
        self.extbans().contains('t')
    }

    /// Whether the person is an operator of a channel.
    #[must_use]
    pub fn is_operator(&self, key: &str) -> bool {
        let rank = |mode: char| {
            let ranks = self.link.isupport.ranks();
            ranks.iter().position(|&(letter, _)| letter == mode).map(|at| (ranks, at))
        };
        let me = self.fold(&self.nick);
        let Some(member) = self.buffers.get(key).and_then(|b| b.members.get(&me)) else { return false };
        // `o`, or anything above it.
        rank('o').is_some_and(|(ranks, at)| {
            ranks.iter().take(at + 1).any(|&(_, prefix)| member.prefixes.contains(prefix))
        })
    }

    // --- bans ---

    /// The account of somebody, as far as it is known from any channel.
    pub(super) fn account_of(&self, nick: &str) -> Option<String> {
        let folded = self.fold(nick);
        self.buffers.values().find_map(|b| b.members.get(&folded)?.account.clone())
    }

    fn find_address(&mut self, plan: BanPlan, asked: fn(BanPlan) -> Asked) {
        let question = Message::new("USERHOST", [plan.who.clone()]);
        if is_mask(&plan.who) || !self.ask(asked(plan.clone()), question) {
            self.answered(asked(plan), &[]);
        }
    }

    /// The masks that stand for somebody, the most reliable first: an account
    /// stays theirs with another nickname and another address.
    fn masks_of(&self, who: &str, answer: &[Message]) -> Vec<String> {
        if is_mask(who) {
            return vec![full_mask(who)];
        }
        let account = self.account_of(who).filter(|_| self.extbans().contains('a'));
        let mut masks: Vec<_> = account.map(|account| format!("~a:{account}")).into_iter().collect();
        masks.extend(host_of(answer).map(|host| format!("*!*@{host}")));
        masks.push(format!("{who}!*@*"));
        masks
    }

    pub(super) fn ban_known(&mut self, plan: &BanPlan, answer: &[Message]) {
        let Some(name) = self.buffers.get(&plan.key).map(|b| b.name.clone()) else { return };
        let Some(mask) = self.masks_of(&plan.who, answer).into_iter().next() else { return };
        let timed = plan.minutes.map(|minutes| format!("{TIMED}{minutes}:")).unwrap_or_default();
        let mute = if plan.mute { MUTE } else { "" };
        self.send_mode(&name, '+', 'b', &[format!("{timed}{mute}{mask}")]);
        if plan.kick && !is_mask(&plan.who) {
            self.send(&Message::new("KICK", [name, plan.who.clone()]));
        }
        self.ask_bans(&plan.key);
    }

    pub(super) fn unban_known(&mut self, plan: BanPlan, answer: &[Message]) {
        let Some(name) = self.buffers.get(&plan.key).map(|b| b.name.clone()) else { return };
        let masks = self.masks_of(&plan.who, answer);
        let fallback = masks.clone();
        if !self.ask(Asked::UnbanFrom(plan, masks), Message::new("MODE", [name.clone(), "b".into()])) {
            self.send_mode(&name, '-', 'b', &fallback);
        }
    }

    pub(super) fn unban_listed(&mut self, plan: &BanPlan, masks: &[String], answer: &[Message]) {
        let Some(name) = self.buffers.get(&plan.key).map(|b| b.name.clone()) else { return };
        let found: Vec<_> = read_bans(answer)
            .into_iter()
            .filter(|ban| ban.mute == plan.mute && masks.iter().any(|m| m.eq_ignore_ascii_case(&ban.who)))
            .map(|ban| ban.mask)
            .collect();
        if found.is_empty() {
            self.tell(Notice::NotBanned { who: plan.who.clone(), channel: name, mute: plan.mute });
            return;
        }
        self.send_mode(&name, '-', 'b', &found);
        self.ask_bans(&plan.key);
    }

    /// One mode with several parameters, as many at a time as the server takes.
    pub(super) fn send_mode(&mut self, channel: &str, sign: char, mode: char, values: &[String]) {
        for some in values.chunks(self.modes_at_once()) {
            let letters: String = std::iter::once(sign).chain(some.iter().map(|_| mode)).collect();
            let params = [channel.to_owned(), letters].into_iter().chain(some.iter().cloned());
            self.send(&Message::new("MODE", params));
        }
    }

    fn modes_at_once(&self) -> usize {
        self.link.isupport.get("MODES").and_then(|n| n.parse().ok()).filter(|&n| n > 0).unwrap_or(3)
    }

    fn ask_bans(&mut self, key: &str) {
        // A long ban list is only for those who look at it.
        if self.looked_at.as_deref() == Some(key)
            && let Some(name) = self.buffers.get(key).map(|b| b.name.clone())
        {
            self.ask(Asked::Bans(key.to_owned()), Message::new("MODE", [name, "b".into()]));
        }
    }

    // --- settings ---

    fn look_at_channel(&mut self, key: &str) {
        let Some(name) = self.buffers.get(key).map(|b| b.name.clone()) else { return };
        self.looked_at = Some(key.to_owned());
        if !self.ask(Asked::Modes(key.to_owned()), Message::new("MODE", [name.clone()])) {
            self.tell_modes(key);
            return;
        }
        if self.link.mode_names.values().any(|mode| mode.kind == 4 && mode.letter.is_none()) {
            self.ask(Asked::NamedModes(key.to_owned()), Message::new("PROP", [name.clone()]));
        }
        self.ask_bans(key);
        if self.link.caps.has("obby.world/channel-bots") {
            self.ask(
                Asked::Bots(key.to_owned()),
                Message::new("CHANNEL", [name, "BOT".into(), "LIST".into()]),
            );
        }
    }

    pub(super) fn on_modes(&mut self, key: &str, answer: &[Message]) {
        if let Some(message) = answer.iter().find(|m| m.command == "324") {
            if let Some(buffer) = self.buffers.get_mut(key) {
                buffer.modes.clear();
            }
            self.apply_modes(key, message.params.get(2..).unwrap_or_default());
        }
        self.tell_modes(key);
    }

    pub(super) fn on_named_modes(&mut self, key: &str, answer: &[Message]) {
        let on: Vec<&str> = answer
            .iter()
            .filter(|m| m.command == "961")
            .flat_map(|m| m.params.iter().skip(2))
            .flat_map(|param| param.split(' '))
            .collect();
        let named: Vec<String> = self
            .link
            .mode_names
            .iter()
            .filter(|(name, mode)| mode.kind == 4 && mode.letter.is_none() && on.contains(&name.as_str()))
            .map(|(name, _)| name.clone())
            .collect();
        if let Some(buffer) = self.buffers.get_mut(key) {
            buffer.modes.extend(named.into_iter().map(|name| (name, String::new())));
        }
        self.tell_modes(key);
    }

    fn switches(&self, modes: &BTreeMap<String, String>) -> Vec<Switch> {
        let order = |name: &str| SWITCHES.iter().position(|(_, n)| *n == name).unwrap_or(SWITCHES.len());
        let encrypts = self.link.isupport.get("ferrix.chat/E2EE").is_some();
        let named: Vec<_> = self.link.mode_names.iter().filter(|(_, mode)| mode.kind == 4).collect();
        let mut switches: Vec<Switch> = if named.is_empty() {
            SWITCHES
                .iter()
                .filter(|(letter, _)| self.link.isupport.mode_kind(*letter) == Some(ModeKind::Flag))
                .map(|(letter, name)| Switch {
                    mode: letter.to_string(),
                    name: (*name).to_owned(),
                    on: modes.contains_key(&letter.to_string()),
                })
                .collect()
        } else {
            named
                .into_iter()
                .filter(|(name, _)| !HIDDEN.contains(&name.as_str()))
                .map(|(name, mode)| {
                    let id = mode.letter.map_or_else(|| name.clone(), String::from);
                    Switch { on: modes.contains_key(&id), mode: id, name: format::clean(name) }
                })
                .collect()
        };
        switches.retain(|s| s.name != "ferrix.chat/encrypted" || s.on || encrypts);
        switches.sort_by_key(|s| (order(&s.name), s.name.clone()));
        switches
    }

    fn tell_modes(&mut self, key: &str) {
        let Some(buffer) = self.buffers.get(key) else { return };
        let modes = &buffer.modes;
        let value = |mode: &str| modes.get(mode).cloned().unwrap_or_default();
        let info = ChannelInfo {
            channel: buffer.name.clone(),
            topic: format::to_plain(&buffer.topic),
            topic_length: self.link.isupport.get("TOPICLEN").and_then(|n| n.parse().ok()),
            operator: self.is_operator(key),
            switches: self.switches(modes),
            // ferrixd never repeats a key, but this person may have used it.
            key: buffer.channel_key.clone().filter(|_| value("k") == "*").unwrap_or_else(|| value("k")),
            limit: value("l"),
            can_end: self.bans_can_end(),
            has_bots: self.link.caps.has("obby.world/channel-bots"),
        };
        self.answer(Answer::Channel(Box::new(info)));
    }

    fn change_channel(&mut self, key: &str, topic: Option<String>, changes: Vec<ModeChange>) {
        let Some(buffer) = self.buffers.get(key) else { return };
        let name = buffer.name.clone();
        let old_key = buffer.modes.get("k").cloned();
        if let Some(topic) = topic {
            let topic = topic.split_whitespace().collect::<Vec<_>>().join(" ");
            self.send(&Message::new("TOPIC", [name.clone(), topic]));
        }
        let (mut lettered, mut ordered) = (Vec::new(), changes);
        // First those that set something: never open for a moment.
        ordered.sort_by_key(|change| !change.on);
        for change in ordered {
            let mut letters = change.mode.chars();
            match (letters.next(), letters.next()) {
                (Some(letter), None) => {
                    if letter == 'k' {
                        // A server may refuse a second key.
                        if let Some(old) = &old_key {
                            let old = if old.is_empty() { "*" } else { old };
                            self.send_mode(&name, '-', 'k', &[old.to_owned()]);
                        }
                        if !change.on {
                            continue;
                        }
                    }
                    lettered.push((letter, change.on, change.value.filter(|_| change.on)));
                }
                (Some(_), Some(_)) => {
                    let sign = if change.on { '+' } else { '-' };
                    self.send(&Message::new("PROP", [name.clone(), format!("{sign}{}", change.mode)]));
                }
                _ => {}
            }
        }
        for some in lettered.chunks(self.modes_at_once()) {
            let mut letters = String::new();
            let mut sign = None;
            for (letter, on, _) in some {
                if sign != Some(*on) {
                    letters.push(if *on { '+' } else { '-' });
                    sign = Some(*on);
                }
                letters.push(*letter);
            }
            let values = some.iter().filter_map(|(_, _, value)| value.clone());
            self.send(&Message::new("MODE", [name.clone(), letters].into_iter().chain(values)));
        }
    }

    // --- changes of modes ---

    /// Takes over changed modes, and returns whose rank has changed.
    pub(super) fn apply_modes(&mut self, key: &str, params: &[String]) {
        let ranks = self.link.isupport.ranks();
        let mut values = params.iter().skip(1);
        let mut on = true;
        for letter in params.first().map_or("", String::as_str).chars() {
            let kind = match letter {
                '+' | '-' => {
                    on = letter == '+';
                    continue;
                }
                letter => self.link.isupport.mode_kind(letter),
            };
            let takes_value = match kind {
                Some(ModeKind::List | ModeKind::Always | ModeKind::Rank) => true,
                Some(ModeKind::WhenSet) => on,
                Some(ModeKind::Flag) | None => false,
            };
            let value = if takes_value { values.next().cloned() } else { None };
            match kind {
                Some(ModeKind::Rank) => {
                    let prefix = ranks.iter().find(|(mode, _)| *mode == letter).map(|&(_, prefix)| prefix);
                    if let (Some(prefix), Some(nick)) = (prefix, value) {
                        self.set_rank(key, &nick, prefix, on);
                    }
                }
                Some(ModeKind::List) => {}
                _ => self.set_channel_mode(key, letter.to_string(), on.then(|| value.unwrap_or_default())),
            }
        }
    }

    fn set_rank(&mut self, key: &str, nick: &str, prefix: char, on: bool) {
        let folded = self.fold(nick);
        let ranks = self.link.isupport.ranks();
        if let Some(member) = self.buffers.get_mut(key).and_then(|b| b.members.get_mut(&folded)) {
            let has = |p: char| if p == prefix { on } else { member.prefixes.contains(p) };
            member.prefixes = ranks.iter().map(|&(_, p)| p).filter(|&p| has(p)).collect();
            self.changes.members.insert(key.to_owned());
        }
    }

    fn set_channel_mode(&mut self, key: &str, mode: String, value: Option<String>) {
        let Some(buffer) = self.buffers.get_mut(key) else { return };
        // Some servers show `*` instead of the key.
        if mode == "k" && value.as_deref() != Some("*") && buffer.channel_key != value {
            buffer.channel_key.clone_from(&value);
            self.changes.store.push(StoreOp::ChannelKey { key: key.to_owned(), channel_key: value.clone() });
        }
        if mode == "E" {
            self.changes.buffers = true;
            self.changes.bots = true;
        }
        match value {
            Some(value) => buffer.modes.insert(mode, value),
            None => buffer.modes.remove(&mode),
        };
    }

    /// `PROP`: the same as `MODE`, with names.
    pub(super) fn on_prop(&mut self, message: &Message, at: i64) {
        if self.is_me(message.param(0)) {
            for item in message.params.iter().skip(1).flat_map(|param| param.split(' ')) {
                match item {
                    "+oper" => self.set_staff(true),
                    "-oper" => self.set_staff(false),
                    _ => {}
                }
            }
            return;
        }
        let key = self.fold(message.param(0));
        if self.buffers.get(&key).is_none_or(|b| b.kind != BufferKind::Channel) {
            return;
        }
        let items: Vec<String> =
            message.params.iter().skip(1).flat_map(|param| param.split(' ')).map(str::to_owned).collect();
        for item in &items {
            let (on, rest) = match (item.strip_prefix('+'), item.strip_prefix('-')) {
                (Some(rest), _) => (true, rest),
                (_, Some(rest)) => (false, rest),
                _ => continue,
            };
            let (name, value) = rest.split_once('=').unwrap_or((rest, ""));
            let mode = self.link.mode_names.get(name).cloned();
            match mode.as_ref().and_then(|mode| mode.letter) {
                Some(letter) => {
                    let change = [format!("{}{letter}", if on { '+' } else { '-' }), value.to_owned()];
                    self.apply_modes(&key, &change);
                }
                // Lists and ranks are no settings of the channel.
                None if mode.is_none_or(|mode| !matches!(mode.kind, 1 | 5)) => {
                    self.set_channel_mode(&key, name.to_owned(), on.then(|| value.to_owned()));
                }
                None => {}
            }
        }
        // Everybody in the channel need not read the key in the history.
        self.event(&key, ferrix_storage::EventKind::Mode, message.nick(), &items.join(" "), at);
    }

    // --- the channels of the network ---

    /// Asks for the public channels.
    pub(super) fn find_channels(&mut self, text: String) {
        match self.link.many_channels {
            Some(large) => self.list_channels(text, large),
            None => {
                self.ask(Asked::ChannelCount(text), Message::new("LUSERS", Vec::<String>::new()));
            }
        }
    }

    pub(super) fn list_channels(&mut self, text: String, large: bool) {
        self.link.many_channels = Some(large);
        let text = text.trim().to_owned();
        let filter = match text.as_str() {
            _ if !large => None,
            "" => Some(format!(">{POPULAR}")),
            words => {
                let mask = words.split([' ', ',']).filter(|w| !w.is_empty()).collect::<Vec<_>>().join("*");
                Some(if mask.contains(['*', '?']) { mask } else { format!("*{mask}*") })
            }
        };
        self.ask(Asked::Channels { text, large }, Message::new("LIST", filter));
    }

    pub(super) fn on_channels(&mut self, text: String, large: bool, answer: &[Message]) {
        let words: Vec<String> = text.to_lowercase().split_whitespace().map(str::to_owned).collect();
        let joined: BTreeSet<&String> =
            self.buffers.iter().filter(|(_, b)| b.joined).map(|(key, _)| key).collect();
        let mut channels: Vec<ListedChannel> = answer
            .iter()
            .filter(|m| m.command == "322")
            .map(|m| ListedChannel {
                name: format::clean(m.param(1)),
                people: m.param(2).parse().unwrap_or(0),
                topic: format::to_plain(m.param(3)).chars().take(300).collect(),
                joined: joined.contains(&self.fold(m.param(1))),
            })
            .filter(|channel| {
                let text = format!("{} {}", channel.name, channel.topic).to_lowercase();
                large || words.iter().all(|word| text.contains(word))
            })
            .collect();
        channels.sort_by(|a, b| b.people.cmp(&a.people).then_with(|| a.name.cmp(&b.name)));
        channels.truncate(LIST_SHOWN);
        self.answer(Answer::Channels { text, channels, large });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn masks_are_completed() {
        for (mask, full) in [
            ("bob", "bob!*@*"),
            ("bob!x", "bob!x@*"),
            ("x@y", "*!x@y"),
            ("a.example", "*!*@a.example"),
            ("~a:bob", "~a:bob"),
            ("*!*@h", "*!*@h"),
        ] {
            assert_eq!(full_mask(mask), full);
        }
    }

    #[test]
    fn reads_the_ban_list() {
        let lines = [
            "367 me #c ~t:2027-01-02T03:04:05Z:~m:~a:eve anna!a@h 1700000000",
            "367 me #c *!*@bad bob 1800000000",
            "367 me #c ~t:5:x",
            "367 me #c ~t:ü",
            "368 me #c :End",
        ];
        let lines: Vec<_> = lines.iter().map(|l| Message::parse(l.as_bytes()).unwrap()).collect();
        let bans = read_bans(&lines);
        assert_eq!(bans[0].who, "*!*@bad");
        let eve = &bans[1];
        assert_eq!((eve.who.as_str(), eve.mute, eve.by.as_str()), ("~a:eve", true, "anna"));
        assert_eq!(eve.until, time::parse("2027-01-02T03:04:05Z").unwrap());
        assert_eq!(bans[2].who, "~t:5:x");
    }
}
