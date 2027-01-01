//! Calls in a channel.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use ferrix_irc::Message;
use serde_json::{Value, json};

use super::{Calls, Output, kem_in, problem_of};
use crate::frames::{self, Frame, Kind, flag};
use crate::keys::{Kem, MediaKey, Wrapped, is_key, new_media_key};
use crate::model::{Active, ChannelCall, Ice, Mode, Order, Participant, Policy, Ringing, Status};
use crate::seal::KEYRING;

/// Messages with keys that come before their sender is known, at most.
const MAX_EARLY: usize = 128;

/// How long the others get to receive a new key, before it is used.
const SWITCH: Duration = Duration::from_millis(1500);

/// What only calls in channels need.
#[derive(Debug, Default)]
pub(super) struct Group {
    /// How the server calls the seat of this person.
    sid: String,
    /// What the request without an answer asked for: a channel or an id.
    asked: Option<String>,
    /// Requests that were given up before the answer came, oldest first. The
    /// server answers in order, so the next answer belongs to the first.
    pub(super) abandoned: Vec<(String, String)>,
    /// The key for everything that goes to the media server.
    key: Option<(MediaKey, u8)>,
    switch_at: Option<Instant>,
    /// Keys by the participant that they are from.
    early: Vec<(String, Value)>,
    /// The last keys of each participant: a new connection to the media server
    /// needs them, and nobody sends them again.
    theirs: HashMap<String, Vec<(MediaKey, u8)>>,
    /// Whether the token of the media server lets the microphone through.
    muted: bool,
}

impl Group {
    pub(super) fn give_up(&mut self, id: &str) {
        let mut abandoned = std::mem::take(&mut self.abandoned);
        if let Some(asked) = self.asked.take() {
            abandoned.push((asked, id.to_owned()));
            if abandoned.len() > 16 {
                abandoned.remove(0);
            }
        }
        *self = Self { abandoned, ..Self::default() };
    }
}

fn media(video: bool) -> &'static str {
    if video { "video" } else { "audio" }
}

fn participant_in(value: &Value) -> Participant {
    let text = |name: &str| value[name].as_str().unwrap_or_default().to_owned();
    let on = |name: &str| value[name] == true;
    Participant {
        sid: text("sid"),
        nick: text("nick"),
        audio: on("audio"),
        video: on("video"),
        screen: on("screen"),
        muted: on("muted"),
        connected: false,
        hand: false,
    }
}

impl Calls {
    // --- what the person wants ---

    /// Starts a call in a channel.
    pub fn start(&mut self, channel: &str, video: bool) {
        if !self.can_begin() || !self.info.group {
            return;
        }
        self.begin_group(channel, video);
        if !self.make_keys("") {
            return;
        }
        let key = self.key_option();
        let encrypted = key.is_some() && (self.prefer_encrypted || self.info.policy == Policy::Required);
        self.group.asked = Some(channel.to_owned());
        let params = ["START", channel, media(video)];
        let encrypted = encrypted.then_some("e2ee");
        self.command(params.into_iter().chain(encrypted).chain(key.as_deref()));
    }

    /// Joins the call of a channel, by its id or the name of the channel.
    /// Another call ends.
    pub fn join(&mut self, target: &str, video: bool) {
        if !self.available || self.busy {
            return;
        }
        if self.active.is_some() {
            if self.is_call(target, true) {
                return;
            }
            self.hang_up("hangup");
        }
        let known = self.channels.values().find(|it| it.id == target || self.same(&it.channel, target));
        let invited = || self.ringing.iter().find(|it| it.id == target)?.channel.clone();
        let channel =
            known.map(|it| it.channel.clone()).or_else(invited).unwrap_or_else(|| target.to_owned());
        self.dismiss(target);
        self.begin_group(&channel, video);
        if self.make_keys("") {
            self.ask_to_join(target);
        }
    }

    fn begin_group(&mut self, channel: &str, video: bool) {
        self.begin(Active {
            id: String::new(),
            peer: channel.to_owned(),
            group: true,
            mode: Mode::Mesh,
            status: Status::Connecting,
            rings: false,
            video,
            since: 0,
            encrypted: false,
            code: None,
        });
    }

    fn key_option(&self) -> Option<String> {
        self.keys.as_ref().map(|keys| format!("key={}", keys.public))
    }

    pub(super) fn ask_to_join(&mut self, target: &str) {
        self.group.asked = Some(target.to_owned());
        let key = self.key_option();
        let video = media(self.local.video);
        self.command(["JOIN", target, video].into_iter().chain(key.as_deref()));
    }

    /// Asks somebody in the channel to come into the call.
    pub fn invite(&mut self, nick: &str) {
        self.moderate("INVITE", nick);
    }

    /// `MUTE`, `UNMUTE`, `KICK` or `BAN` for somebody, or `END`.
    pub fn moderate(&mut self, action: &str, nick: &str) {
        let Some(id) =
            self.active.as_ref().filter(|it| it.group && !it.id.is_empty()).map(|it| it.id.clone())
        else {
            return;
        };
        let nick = Some(nick).filter(|nick| !nick.is_empty());
        self.command([action, &id].into_iter().chain(nick));
    }

    /// Raises the hand, or takes it down.
    pub fn set_hand(&mut self, raised: bool) {
        let Some(active) = self.active.clone().filter(|it| it.group && !it.id.is_empty()) else { return };
        self.local.hand = raised;
        self.tell_hand(&active.peer, &active.id, raised);
    }

    fn tell_hand(&mut self, to: &str, id: &str, raised: bool) {
        let hand = if raised { "raised" } else { "lowered" };
        self.send(Message::new("TAGMSG", [to]).with_tag(frames::HAND, hand).with_tag(frames::ID, id));
    }

    pub(super) fn on_hand(&mut self, nick: &str, id: &str, raised: bool) {
        if !self.is_call(id, true) {
            return;
        }
        if self.is_me(nick) {
            self.local.hand = raised;
        } else if let Some(participant) = self.sid_of(nick).and_then(|sid| self.participants.get_mut(&sid)) {
            participant.hand = raised;
        }
    }

    // --- lines of the server ---

    pub(super) fn on_group_line(&mut self, message: &Message, ignored: impl Fn(&str) -> bool) {
        let param = |index| message.param(index);
        match param(0) {
            "STARTED" => self.channel_call(param(1), param(2), param(3), "0", param(4)),
            "ACTIVE" => self.channel_call(param(1), param(2), param(3), param(4), param(5)),
            "ENDED" => {
                let key = self.mapping.fold(param(1));
                if self.channels.get(&key).is_some_and(|call| call.id == param(2)) {
                    self.channels.remove(&key);
                }
                self.dismiss(param(2));
                if self.is_call(param(2), true) {
                    self.finish(Some(param(3)).filter(|it| !it.is_empty()).unwrap_or("ended"));
                }
            }
            "JOINED" => {
                if let Ok(info) = serde_json::from_str::<Value>(param(3)) {
                    self.on_joined(param(1), param(2), &info);
                }
            }
            "PARTICIPANT" => self.on_participant(param(1), param(2), param(3), param(4)),
            "INVITE" => {
                let (id, from) = (param(1), message.nick());
                if ignored(from) || self.is_call(id, true) || self.ringing.iter().any(|it| it.id == id) {
                    return;
                }
                self.ringing.push(Ringing {
                    id: id.to_owned(),
                    from: from.to_owned(),
                    channel: Some(param(2).to_owned()),
                    video: param(3) == "video",
                });
            }
            "INVITED" => self.problem("invited"),
            "MUTED" if self.is_call(param(1), true) => {
                self.set_muted(true);
                self.problem("muted");
            }
            "UNMUTED" if self.is_call(param(1), true) => {
                self.set_muted(false);
                self.problem("unmuted");
            }
            "KICKED" if self.is_call(param(1), true) => self.finish("kicked"),
            "LEFT" if param(2) != "left" && self.is_call(param(1), true) => self.finish(param(2)),
            _ => {}
        }
    }

    fn channel_call(&mut self, channel: &str, id: &str, media: &str, count: &str, by: &str) {
        let call = ChannelCall {
            id: id.to_owned(),
            channel: channel.to_owned(),
            video: media == "video",
            count: count.parse().unwrap_or(0),
            by: by.to_owned(),
        };
        self.channels.insert(self.mapping.fold(channel), call);
    }

    pub(super) fn forget_channel(&mut self, channel: &str) {
        self.channels.remove(&self.mapping.fold(channel));
        if self.active.as_ref().is_some_and(|it| it.group && self.same(&it.peer, channel)) {
            self.finish("not-on-channel");
        }
    }

    pub(super) fn renamed(&mut self, from: &str, to: &str) {
        if let Some(participant) = self.sid_of(from).and_then(|sid| self.participants.get_mut(&sid)) {
            to.clone_into(&mut participant.nick);
        }
        if let Some(active) = &mut self.active
            && !active.group
            && self.mapping.eq(&active.peer, from)
        {
            to.clone_into(&mut active.peer);
        }
        for ringing in &mut self.ringing {
            if self.mapping.eq(&ringing.from, from) {
                to.clone_into(&mut ringing.from);
            }
        }
    }

    /// Takes a request that was given up, if this answer belongs to it.
    fn take_abandoned(&mut self, about: &str) -> bool {
        let found = self
            .group
            .abandoned
            .iter()
            .position(|(target, id)| self.mapping.eq(target, about) || (!id.is_empty() && id == about));
        found.map(|index| self.group.abandoned.remove(index)).is_some()
    }

    pub(super) fn join_refused(&mut self, sub: &str, code: &str, context: &[&str]) {
        if self.take_abandoned(context.get(1).copied().unwrap_or_default()) {
            return;
        }
        if !self.group.abandoned.is_empty() {
            self.group.abandoned.remove(0);
            return;
        }
        let connecting = self.active.as_ref().is_some_and(|it| it.group && it.status != Status::Connected);
        if self.group.asked.take().is_none() && connecting {
            return;
        }
        let running = context.get(2).copied().unwrap_or_default();
        if connecting && sub == "START" && code == "ALREADY_ACTIVE" && !running.is_empty() {
            // Somebody was faster: theirs is as good.
            self.ask_to_join(running);
        } else if self.active.as_ref().is_some_and(|it| it.group) {
            self.finish(problem_of(code));
        } else {
            self.problem(problem_of(code));
        }
    }

    /// The server let this person in, for the first time or again.
    fn on_joined(&mut self, id: &str, channel: &str, info: &Value) {
        if !self.take_abandoned(id) {
            self.take_abandoned(channel);
        }
        let wanted = self.active.as_ref().filter(|it| it.group).is_some_and(|active| {
            if active.id.is_empty() {
                let asked = self.group.asked.as_deref();
                asked.is_some_and(|asked| asked == id || self.same(asked, channel))
            } else {
                active.id == id
            }
        });
        if !wanted {
            self.command(["LEAVE", id]);
            return;
        }
        self.group.asked = None;
        let encrypted = info["e2ee"] == true;
        if encrypted && self.keys.is_none() {
            self.refuse("encryption-required");
            return;
        }
        let server = info["mode"] == "sfu";
        let sid = info["self"]["sid"].as_str().unwrap_or_default();
        let again = self.active.as_ref().is_some_and(|active| active.id == id);
        let same_seat = again && self.group.sid == sid;
        if let Some(active) = &mut self.active {
            id.clone_into(&mut active.id);
            channel.clone_into(&mut active.peer);
            active.mode = if server { Mode::Server } else { Mode::Mesh };
            active.encrypted = encrypted;
            active.video = info["media"] == "video";
        }
        if let Some(keys) = &mut self.keys {
            id.clone_into(&mut keys.id);
        }
        sid.clone_into(&mut self.group.sid);
        let muted = info["self"]["muted"] == true;
        let ice: Ice = serde_json::from_value(info["ice"].clone()).unwrap_or_default();
        if !same_seat {
            // Another seat is a fresh start: the others forgot the old one.
            self.order(Order::Begin { ice, encrypted });
            self.linked.clear();
            self.public.clear();
            self.group.theirs.clear();
        }
        self.local.muted = muted;
        self.local.audio &= !muted;
        self.order(Order::Send(self.local));

        let there: Vec<&Value> = info["participants"].as_array().into_iter().flatten().collect();
        let gone: Vec<String> = self
            .participants
            .keys()
            .filter(|sid| !there.iter().any(|it| it["sid"].as_str() == Some(sid)))
            .cloned()
            .collect();
        let mut left = false;
        for sid in gone {
            left |= self.drop_participant(&sid);
        }
        let mut newcomers = Vec::new();
        for it in &there {
            let fresh = participant_in(it);
            let old = self.participants.get(&fresh.sid);
            let (connected, hand) = old.map_or((false, false), |old| (old.connected, old.hand));
            let (sid, nick) = (fresh.sid.clone(), fresh.nick.clone());
            self.participants.insert(sid.clone(), Participant { connected, hand, ..fresh });
            if encrypted && let Some(key) = it["key"].as_str().filter(|key| is_key(key)) {
                self.public.insert(sid.clone(), key.to_owned());
                self.send_kem(&sid, &nick);
            }
            newcomers.push(sid);
        }
        self.update_code();
        if server {
            self.join_server(info, same_seat, muted, left);
        } else if same_seat {
            self.order(Order::Restart);
        } else {
            let alone = newcomers.is_empty();
            // Whoever comes makes the offers to everybody there.
            for link in newcomers {
                if !encrypted {
                    self.order(Order::Plain { link: link.clone() });
                }
                self.order(Order::Connect { link, polite: false });
            }
            if alone {
                self.on_state(crate::model::LinkState::Connected);
            }
        }
        self.send_media();
        if let Some((_, count)) =
            self.channels.values_mut().find(|call| call.id == id).map(|call| ((), &mut call.count))
        {
            *count = u32::try_from(there.len()).unwrap_or(u32::MAX).saturating_add(1);
        }
    }

    fn join_server(&mut self, info: &Value, same_seat: bool, muted: bool, left: bool) {
        let encrypted = self.active.as_ref().is_some_and(|active| active.encrypted);
        if same_seat && self.group.muted == muted {
            if left && encrypted {
                self.new_key();
            }
            return;
        }
        self.group.muted = muted;
        if encrypted {
            let Ok(key) = new_media_key() else {
                self.refuse("encryption-failed");
                return;
            };
            self.order(Order::OurKey { key: key.clone(), index: 0 });
            self.group.key = Some((key, 0));
            self.group.switch_at = None;
            let sids: Vec<String> = self.participants.keys().cloned().collect();
            for sid in sids {
                self.send_media_key(&sid);
            }
            let known: Vec<_> = self
                .group
                .theirs
                .iter()
                .flat_map(|(who, keys)| {
                    keys.iter().map(|(key, index)| Order::TheirKey {
                        who: who.clone(),
                        key: key.clone(),
                        index: *index,
                    })
                })
                .collect();
            for order in known {
                self.order(order);
            }
        }
        let text = |name: &str| info["sfu"][name].as_str().unwrap_or_default().to_owned();
        self.order(Order::Server { url: text("url"), token: text("token") });
    }

    fn on_participant(&mut self, id: &str, nick: &str, event: &str, flags: &str) {
        if let Some(call) = self.channels.values_mut().find(|call| call.id == id) {
            match event {
                "JOIN" => call.count = call.count.saturating_add(1),
                "LEAVE" => call.count = call.count.saturating_sub(1),
                _ => {}
            }
        }
        if !self.is_call(id, true) {
            return;
        }
        let sid = flag(flags, "sid").unwrap_or(nick).to_owned();
        if sid == self.group.sid {
            return;
        }
        if event == "LEAVE" {
            if self.drop_participant(&sid) {
                // Whoever left must not hear what comes now.
                self.new_key();
            }
            self.update_code();
            return;
        }
        if event == "JOIN" && self.local.hand && !self.is_me(nick) {
            self.tell_hand(nick, id, true);
        }
        let on = |name| flag(flags, name) == Some("on");
        let (audio, video, screen) = (on("audio"), on("video"), on("screen"));
        let muted = flag(flags, "muted") == Some("yes");
        let server = self.active.as_ref().is_some_and(|active| active.mode == Mode::Server);
        let participant = self.participants.entry(sid.clone()).or_insert_with(|| Participant {
            sid: sid.clone(),
            connected: server,
            ..Participant::default()
        });
        nick.clone_into(&mut participant.nick);
        (participant.audio, participant.video, participant.screen) = (audio, video, screen);
        participant.muted = muted;
        let encrypted = self.active.as_ref().is_some_and(|active| active.encrypted);
        if encrypted
            && let Some(key) = flag(flags, "key").filter(|key| is_key(key))
            && self.public.get(&sid).is_none_or(|known| known != key)
        {
            self.public.insert(sid.clone(), key.to_owned());
            self.linked.remove(&sid);
            self.update_code();
            self.send_kem(&sid, nick);
            let early = std::mem::take(&mut self.group.early);
            let (now, later) = early.into_iter().partition(|(_, payload)| payload["from"] == *sid);
            self.group.early = later;
            for (from, payload) in now {
                self.on_group_key(&from, payload);
            }
        }
    }

    /// Returns whether they had a key.
    fn drop_participant(&mut self, sid: &str) -> bool {
        self.participants.remove(sid);
        self.linked.remove(sid);
        self.group.theirs.remove(sid);
        self.group.early.retain(|(_, payload)| payload["from"] != *sid);
        self.order(Order::Drop { link: sid.to_owned() });
        self.public.remove(sid).is_some()
    }

    fn set_muted(&mut self, muted: bool) {
        self.local.muted = muted;
        self.local.audio &= !muted;
        self.order(Order::Send(self.local));
    }

    // --- frames of other participants ---

    pub(super) fn on_group_frame(&mut self, frame: Frame) {
        let Some(active) = self.active.clone() else { return };
        if frame.kind == Kind::Key {
            if let Some(payload) = frame.payload {
                self.on_group_key(&frame.from, payload);
            }
            return;
        }
        let Some(link) = self.sid_of(&frame.from) else { return };
        if frame.kind == Kind::Media {
            self.on_media(&link, &frame.media);
            return;
        }
        let (Mode::Mesh, Some(payload)) = (active.mode, frame.payload) else { return };
        if frame.kind == Kind::Offer {
            if !active.encrypted {
                self.order(Order::Plain { link: link.clone() });
            }
            // (The transport knows whether it has this link already.)
            self.order(Order::Answer { link: link.clone(), offer: payload });
            if self.local.screen {
                self.send_media();
            }
        } else if matches!(frame.kind, Kind::Answer | Kind::Candidate) {
            self.order(Order::Signal { link, payload });
        }
    }

    /// A message with a key, if it is for this seat and from whom it says.
    fn on_group_key(&mut self, from: &str, payload: Value) {
        if payload["to"] != *self.group.sid || self.keys.is_none() {
            return;
        }
        let sid = payload["from"].as_str().unwrap_or_default().to_owned();
        let (Some(participant), Some(public)) = (self.participants.get(&sid), self.public.get(&sid).cloned())
        else {
            if self.group.early.len() < MAX_EARLY {
                self.group.early.push((from.to_owned(), payload));
            }
            return;
        };
        if !self.same(&participant.nick, from) {
            return;
        }
        let nick = participant.nick.clone();
        let Some(keys) = &mut self.keys else { return };
        if let Some(kem) = kem_in(&payload) {
            let was_ready = keys.ready(&public);
            match keys.receive(&public, &kem) {
                Ok(reply) => {
                    let ready = keys.ready(&public);
                    if let Some(reply) = reply {
                        self.tell_kem(&sid, &nick, &reply);
                    }
                    if ready && !was_ready {
                        self.agreed(&sid);
                    }
                }
                Err(_) => self.problem("encryption-failed"),
            }
        } else if let Ok(wrapped) = serde_json::from_value::<Wrapped>(payload.clone()) {
            if !keys.ready(&public) {
                // Their key overtook what it is wrapped with.
                if self.group.early.len() < MAX_EARLY {
                    self.group.early.push((from.to_owned(), payload));
                }
                return;
            }
            match keys.unwrap(&public, &wrapped) {
                Ok(key) => {
                    let known = self.group.theirs.entry(sid.clone()).or_default();
                    known.retain(|(_, index)| *index != wrapped.idx);
                    known.push((key.clone(), wrapped.idx));
                    if known.len() > 4 {
                        known.remove(0);
                    }
                    self.order(Order::TheirKey { who: sid, key, index: wrapped.idx });
                }
                Err(_) => self.problem("encryption-failed"),
            }
        }
    }

    /// Everything to derive keys with this participant is there.
    fn agreed(&mut self, sid: &str) {
        if self.active.as_ref().is_some_and(|active| active.mode == Mode::Server) {
            self.send_media_key(sid);
            let early = std::mem::take(&mut self.group.early);
            let (now, later) = early.into_iter().partition(|(_, payload)| payload["from"] == *sid);
            self.group.early = later;
            for (from, payload) in now {
                self.on_group_key(&from, payload);
            }
        } else {
            self.link_keys(sid);
        }
    }

    fn send_kem(&mut self, sid: &str, nick: &str) {
        let Some(public) = self.public.get(sid) else { return };
        if let Some(kem) = self.keys.as_mut().and_then(|keys| keys.outbox(public)) {
            self.tell_kem(sid, nick, &kem);
        }
    }

    fn tell_kem(&mut self, sid: &str, nick: &str, kem: &Kem) {
        let Some(id) = self.active.as_ref().map(|active| active.id.clone()) else { return };
        let payload = json!({ "from": self.group.sid, "to": sid, "kem": kem });
        self.frame(nick, Kind::Key, &id, Some(&payload), &[]);
    }

    /// Gives a participant our key for the media server, if both sides are
    /// ready for that. Otherwise it follows in [`Calls::agreed`].
    fn send_media_key(&mut self, sid: &str) {
        let Some(id) = self.active.as_ref().map(|active| active.id.clone()) else { return };
        let (Some(participant), Some(public)) = (self.participants.get(sid), self.public.get(sid)) else {
            return;
        };
        let (Some(keys), Some((key, index))) = (&mut self.keys, &self.group.key) else { return };
        if !keys.ready(public) {
            return;
        }
        if let Ok(wrapped) = keys.wrap(public, &self.group.sid, sid, *index, key) {
            let nick = participant.nick.clone();
            self.frame(&nick, Kind::Key, &id, Some(&json!(wrapped)), &[]);
        }
    }

    /// Somebody left: everybody else gets a new key.
    fn new_key(&mut self) {
        let Some((_, index)) = self.group.key else { return };
        let Ok(key) = new_media_key() else {
            self.out.push_back(Output::Problem("encryption-failed".into()));
            return;
        };
        self.group.key = Some((key, (index + 1) % KEYRING));
        self.group.switch_at = Some(Instant::now() + SWITCH);
        let sids: Vec<String> = self.participants.keys().cloned().collect();
        for sid in sids {
            self.send_media_key(&sid);
        }
    }

    pub(super) fn tick_group(&mut self, now: Instant) {
        if self.group.switch_at.is_some_and(|at| now >= at) {
            self.group.switch_at = None;
            if let Some((key, index)) = self.group.key.clone() {
                self.order(Order::OurKey { key, index });
            }
        }
    }
}
