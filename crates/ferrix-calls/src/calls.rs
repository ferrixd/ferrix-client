//! The calls of one network, without any I/O.
//!
//! [`Calls`] takes the lines of the server, what the person wants and what the
//! transport reports. It gives back lines to send and orders for the transport.

mod group;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::time::{Duration, Instant};

use ferrix_irc::{CaseMapping, Message, time};
use serde_json::{Value, json};

use crate::frames::{self, Assembler, Frame, Kind, flag};
use crate::keys::{CallKeys, Kem, is_key, safety_code};
use crate::model::{
    Active, ChannelCall, Event, Ice, Info, Level, LinkState, Local, Mode, Order, Participant, Policy,
    Privacy, Ringing, SCREEN, SignalKind, Status, View,
};

/// The other person of a call between two.
pub(crate) const OTHER: &str = "other";

/// How long the answer to `CALL ICE` may take.
const ICE_PATIENCE: Duration = Duration::from_secs(5);

/// Something for the outside.
#[derive(Debug, Clone, PartialEq)]
pub enum Output {
    Send(Message),
    Order(Order),
    /// A call is over, or did not start; the code says why.
    Ended {
        peer: String,
        reason: String,
    },
    /// Something went wrong or changed in a call that goes on.
    Problem(String),
}

/// What waits for the ICE servers.
#[derive(Debug)]
enum Waiting {
    Place,
    Accept { offer: Value },
}

/// The calls of one network.
#[derive(Debug, Default)]
pub struct Calls {
    /// The nickname of this person, and how names are compared.
    me: String,
    mapping: CaseMapping,
    available: bool,
    info: Info,
    privacy: Privacy,
    /// Whether the person has changed it, and waits to hear if that works.
    chosen: bool,
    /// Whether a call goes on in another network.
    pub busy: bool,
    /// Whether channel calls are started encrypted.
    pub prefer_encrypted: bool,

    active: Option<Active>,
    local: Local,
    participants: BTreeMap<String, Participant>,
    ringing: Vec<Ringing>,
    channels: BTreeMap<String, ChannelCall>,

    assembler: Assembler,
    /// Offers that the person has not answered, by the id of the call.
    offers: HashMap<String, Value>,
    /// Candidates for connections that are not there yet.
    early: HashMap<String, Vec<Value>>,
    ice: Option<(Ice, Instant)>,
    waiting: Option<(Waiting, Instant)>,
    ring_until: Option<Instant>,
    first_offer: bool,
    /// Who was called last and did not answer.
    tried: Option<(String, Instant)>,

    keys: Option<CallKeys>,
    /// The announced keys of the others.
    public: HashMap<String, String>,
    /// Who the transport has the keys of.
    linked: HashSet<String>,
    /// Goes with the answer to a call.
    kem_reply: Option<Kem>,
    group: group::Group,
    out: VecDeque<Output>,
}

impl Calls {
    /// The connection is ready: `available` tells whether the server has
    /// calls.
    pub fn connected(&mut self, available: bool) {
        self.ice = None;
        self.group.abandoned.clear();
        self.available = available;
        self.chosen = false;
        if !available {
            if self.active.is_some() {
                self.finish("lost");
            }
            return;
        }
        self.command(["INFO"]);
        if self.privacy != Privacy::All {
            self.command(["PRIVACY", self.privacy.name()]);
        }
        let Some(active) = &self.active else { return };
        if active.group {
            // The server kept the place for a while.
            let target = if active.id.is_empty() { active.peer.clone() } else { active.id.clone() };
            self.ask_to_join(&target);
        } else {
            self.send_media();
        }
    }

    /// The connection is gone. A call goes on: its sound takes another way.
    pub fn disconnected(&mut self) {
        self.channels.clear();
        for ringing in std::mem::take(&mut self.ringing) {
            self.forget(&ringing.id);
        }
        if self.active.as_ref().is_some_and(|active| active.status == Status::Outgoing) {
            self.finish("lost");
        }
    }

    /// Who the person is right now. Call it whenever that may have changed.
    pub fn set_names(&mut self, me: &str, mapping: CaseMapping) {
        if self.me != me {
            me.clone_into(&mut self.me);
        }
        self.mapping = mapping;
    }

    pub fn take_output(&mut self) -> VecDeque<Output> {
        std::mem::take(&mut self.out)
    }

    #[must_use]
    pub fn view(&self) -> View {
        View {
            available: self.available,
            info: self.info.clone(),
            privacy: self.privacy,
            active: self.active.clone(),
            ringing: self.ringing.clone(),
            participants: self.participants.values().cloned().collect(),
            local: self.local,
            channels: self.channels.values().cloned().collect(),
        }
    }

    #[must_use]
    pub const fn is_active(&self) -> bool {
        self.active.is_some()
    }

    // --- small helpers ---

    fn send(&mut self, message: Message) {
        self.out.push_back(Output::Send(message));
    }

    fn command<'a>(&mut self, params: impl IntoIterator<Item = &'a str>) {
        self.send(Message::new("CALL", params));
    }

    fn order(&mut self, order: Order) {
        self.out.push_back(Output::Order(order));
    }

    fn problem(&mut self, code: &str) {
        self.out.push_back(Output::Problem(code.to_owned()));
    }

    fn same(&self, a: &str, b: &str) -> bool {
        self.mapping.eq(a, b)
    }

    fn is_me(&self, nick: &str) -> bool {
        self.same(nick, &self.me)
    }

    fn is_call(&self, id: &str, group: bool) -> bool {
        self.active.as_ref().is_some_and(|active| active.group == group && active.id == id)
    }

    fn sid_of(&self, nick: &str) -> Option<String> {
        self.participants.values().find(|p| self.same(&p.nick, nick)).map(|p| p.sid.clone())
    }

    /// Sends a frame to somebody. One that is too large ends a call that
    /// waits for its answer, because none can come.
    fn frame(&mut self, to: &str, kind: Kind, id: &str, payload: Option<&Value>, extra: &[(&str, &str)]) {
        match frames::messages(to, kind, id, payload, extra) {
            Some(messages) => {
                for message in messages {
                    self.send(message);
                }
            }
            None => {
                self.problem("too-large");
                if self.active.as_ref().is_some_and(|it| !it.group && it.since == 0) {
                    self.hang_up("error");
                }
            }
        }
    }

    // --- lines of the server ---

    /// Reads a line, if it is about calls. `ignored` tells whose calls the
    /// person does not want to hear of.
    pub fn line(&mut self, message: &Message, ignored: impl Fn(&str) -> bool) {
        match message.command.as_str() {
            "TAGMSG" => self.on_tags(message, ignored),
            "CALL" => self.on_call(message, ignored),
            "JOIN" if self.available && self.is_me(message.nick()) => {
                self.command(["LIST", message.param(0)]);
            }
            "PART" if self.is_me(message.nick()) => self.forget_channel(message.param(0)),
            "KICK" if self.is_me(message.param(1)) => self.forget_channel(message.param(0)),
            "NICK" => self.renamed(message.nick(), message.param(0)),
            _ => {}
        }
    }

    /// Reads a refusal. Returns whether it was about a call.
    pub fn refused(&mut self, message: &Message) -> bool {
        const SIGNALS: &[&str] = &[
            "INVALID_CALL",
            "CALL_NOT_ALLOWED",
            "CALL_UNAVAILABLE",
            "CALL_ENDED",
            "NO_SUCH_CALL",
            "CALL_LIMIT",
            "RATE_LIMITED",
            "ACCOUNT_REQUIRED",
        ];
        let code = message.param(1);
        let context: Vec<&str> = message.params.iter().skip(2).map(String::as_str).collect();
        match message.param(0) {
            "TAGMSG" if SIGNALS.contains(&code) => {
                let id = self.active.as_ref().map(|active| active.id.as_str());
                let about = id.is_some_and(|id| context.contains(&id));
                let outgoing = self.active.as_ref().is_some_and(|it| it.status == Status::Outgoing);
                if about && outgoing {
                    self.finish(problem_of(code));
                } else if !about {
                    self.problem(problem_of(code));
                }
                true
            }
            "CALL" => {
                match context.first() {
                    Some(&sub @ ("START" | "JOIN")) => self.join_refused(sub, code, &context),
                    Some(&"ICE") => {
                        self.waiting = None;
                        if self.active.as_ref().is_some_and(|it| !it.group) {
                            self.hang_up(problem_of(code));
                        }
                    }
                    // Nobody has asked for these: Ferrix does so by itself.
                    Some(&("INFO" | "LIST")) => {}
                    Some(&"PRIVACY") => {
                        // At each connection Ferrix says it by itself, and a server
                        // may not take it from guests.
                        if std::mem::take(&mut self.chosen) || code != "ACCOUNT_REQUIRED" {
                            self.problem(problem_of(code));
                        }
                    }
                    _ => self.problem(problem_of(code)),
                }
                true
            }
            _ => false,
        }
    }

    /// The server knows nobody of this name. Returns whether that was about a
    /// call.
    pub fn nobody(&mut self, nick: &str) -> bool {
        let active = self.active.as_ref();
        if active.is_some_and(|it| !it.group && it.status == Status::Outgoing && self.same(&it.peer, nick)) {
            self.finish("unavailable");
            return true;
        }
        let tried = self.tried.as_ref();
        tried.is_some_and(|(who, at)| at.elapsed().as_secs() < 5 && self.same(who, nick))
    }

    fn on_tags(&mut self, message: &Message, ignored: impl Fn(&str) -> bool) {
        if let Some(hand) = message.tag(frames::HAND) {
            self.on_hand(message.nick(), message.tag(frames::ID).unwrap_or_default(), hand == "raised");
        }
        if message.tag(frames::CALL).is_none() {
            return;
        }
        // (A server has no user name. What it says about a call counts.)
        if message.source.as_ref().is_none_or(|source| source.user.is_none()) {
            if message.tag(frames::CALL) == Some("hangup") {
                let id = message.tag(frames::ID).unwrap_or_default();
                self.dismiss(id);
                if self.is_call(id, false) {
                    self.finish(message.tag(frames::REASON).unwrap_or("ended"));
                }
            }
            return;
        }
        let from = message.nick();
        let Some(frame) = self.assembler.push(message, from) else { return };
        if self.is_call(&frame.id, true) {
            self.on_group_frame(frame);
        } else if self.is_call(&frame.id, false)
            && self.active.as_ref().is_some_and(|active| self.same(&active.peer, from))
        {
            self.on_direct_frame(frame);
        } else {
            self.on_other_frame(frame, ignored);
        }
    }

    /// A frame of the call between two that goes on.
    fn on_direct_frame(&mut self, frame: Frame) {
        let placed = self.active.as_ref().is_some_and(|active| active.status == Status::Outgoing);
        match frame.kind {
            Kind::Offer | Kind::Answer => {
                if let Some(payload) = frame.payload {
                    self.on_description(&frame.id, frame.kind == Kind::Answer, payload);
                }
            }
            Kind::Candidate => {
                if let Some(payload) = frame.payload {
                    self.order(Order::Signal { link: OTHER.into(), payload });
                }
            }
            Kind::Ringing => {
                if let Some(active) = &mut self.active {
                    active.rings = true;
                }
            }
            Kind::Media => self.on_media(OTHER, &frame.media),
            Kind::Key => {
                if let Some(kem) = frame.payload.as_ref().and_then(kem_in) {
                    self.on_direct_kem(&frame.id, &kem);
                }
            }
            Kind::Reject => self.finish(match frame.reason.as_str() {
                reason @ ("busy" | "unavailable" | "e2ee") => reason,
                _ => "rejected",
            }),
            Kind::Hangup => self.finish(match frame.reason.as_str() {
                "e2ee" => "e2ee",
                _ if placed => "cancelled",
                _ => "hangup",
            }),
            Kind::Part => {}
        }
    }

    /// A frame of a call this person does not take part in.
    fn on_other_frame(&mut self, frame: Frame, ignored: impl Fn(&str) -> bool) {
        match frame.kind {
            Kind::Offer => {
                let Some(offer) = frame.payload.filter(is_offer) else { return };
                // (They are not even to learn that they are ignored.)
                if ignored(&frame.from) || self.ringing.iter().any(|ringing| ringing.id == frame.id) {
                    return;
                }
                if self.busy || self.active.is_some() {
                    self.frame(&frame.from, Kind::Reject, &frame.id, None, &[(frames::REASON, "busy")]);
                    return;
                }
                self.offers.insert(frame.id.clone(), offer);
                self.frame(&frame.from, Kind::Ringing, &frame.id, None, &[]);
                let video = frame.media == "video";
                self.ringing.push(Ringing { id: frame.id, from: frame.from, channel: None, video });
            }
            Kind::Candidate => {
                if let (true, Some(payload)) = (self.offers.contains_key(&frame.id), frame.payload) {
                    let early = self.early.entry(frame.id).or_default();
                    if early.len() < 64 {
                        early.push(payload);
                    }
                }
            }
            Kind::Reject | Kind::Hangup => self.dismiss(&frame.id),
            _ => {}
        }
    }

    /// What somebody says that they send.
    fn on_media(&mut self, sid: &str, flags: &str) {
        let Some(participant) = self.participants.get_mut(sid) else { return };
        participant.audio = flag(flags, "audio") != Some("off");
        participant.video = flag(flags, "video") == Some("on");
        // (`on`, or the name of the stream that it is in.)
        if let Some(screen) = flag(flags, "screen") {
            participant.screen = screen != "off";
        }
    }

    fn on_call(&mut self, message: &Message, ignored: impl Fn(&str) -> bool) {
        match message.param(0) {
            "INFO" => {
                if let Ok(info) = serde_json::from_str::<Value>(message.param(1)) {
                    self.info = info_in(&info);
                }
            }
            "ICE" => {
                let ice: Value = serde_json::from_str(message.param(1)).unwrap_or_default();
                let ttl = ice["ttl"].as_u64().unwrap_or(600).saturating_sub(60).clamp(60, 86_400);
                let ice = serde_json::from_value::<Ice>(ice).unwrap_or_default();
                self.ice = Some((ice, Instant::now() + Duration::from_secs(ttl)));
                self.go_on();
            }
            "PRIVACY" => self.privacy = Privacy::from_name(message.param(1)).unwrap_or(self.privacy),
            _ => self.on_group_line(message, ignored),
        }
    }

    // --- what the person wants ---

    fn can_begin(&self) -> bool {
        self.available && !self.busy && self.active.is_none()
    }

    /// Calls somebody.
    pub fn place(&mut self, nick: &str, video: bool) {
        if !self.can_begin() {
            return;
        }
        let id = frames::new_id();
        self.begin(Active {
            id: id.clone(),
            peer: nick.to_owned(),
            group: false,
            mode: Mode::Direct,
            status: Status::Outgoing,
            rings: false,
            video,
            since: 0,
            encrypted: false,
            code: None,
        });
        if !self.make_keys(&id) {
            return;
        }
        self.wait_for_ice(Waiting::Place);
    }

    fn begin(&mut self, active: Active) {
        self.local = Local { audio: true, video: active.video, ..Local::default() };
        self.active = Some(active);
        self.first_offer = true;
    }

    /// Takes a call, or an invitation to one.
    pub fn accept(&mut self, id: &str, video: bool) {
        let Some(ringing) = self.ringing.iter().find(|ringing| ringing.id == id).cloned() else { return };
        if ringing.channel.is_some() {
            self.join(id, video);
            return;
        }
        let Some(offer) = self.offers.remove(id) else { return };
        if !self.can_begin() {
            return;
        }
        let early = self.early.remove(id);
        self.dismiss(id);
        self.early.extend(early.map(|early| (id.to_owned(), early)));
        self.begin(Active {
            id: id.to_owned(),
            peer: ringing.from,
            group: false,
            mode: Mode::Direct,
            status: Status::Connecting,
            rings: false,
            video: ringing.video,
            since: 0,
            encrypted: false,
            code: None,
        });
        self.local.video = video;
        let theirs = offer["key"].as_str().is_some_and(is_key);
        if !theirs && self.info.policy == Policy::Required {
            self.problem("peer-cannot-encrypt");
            self.hang_up("e2ee");
            return;
        }
        if theirs && !self.make_keys(id) {
            return;
        }
        self.wait_for_ice(Waiting::Accept { offer });
    }

    /// Does not take a call.
    pub fn reject(&mut self, id: &str) {
        let Some(ringing) = self.ringing.iter().find(|ringing| ringing.id == id).cloned() else { return };
        self.dismiss(id);
        if ringing.channel.is_none() {
            self.frame(&ringing.from, Kind::Reject, id, None, &[]);
        }
    }

    /// Ends the call for this person.
    pub fn hang_up(&mut self, reason: &str) {
        let Some(active) = self.active.clone() else { return };
        if !active.group {
            let extra = [(frames::REASON, reason)];
            let extra = if reason == "hangup" { &[][..] } else { &extra };
            self.frame(&active.peer, Kind::Hangup, &active.id, None, extra);
        } else if !active.id.is_empty() {
            self.command(["LEAVE", &active.id]);
        }
        self.finish(reason);
    }

    /// Turns the microphone on or off.
    pub fn set_audio(&mut self, on: bool) {
        if on && self.local.muted {
            self.problem("muted");
        } else if self.local.audio != on {
            self.local.audio = on;
            self.local_changed();
        }
    }

    pub fn set_video(&mut self, on: bool) {
        if self.local.video != on {
            self.local.video = on;
            self.local_changed();
        }
    }

    pub fn set_screen(&mut self, on: bool) {
        if on && !self.info.screen_share {
            self.problem("not-allowed");
        } else if self.local.screen != on {
            self.local.screen = on;
            self.local_changed();
        }
    }

    fn local_changed(&mut self) {
        if self.active.is_some() {
            self.order(Order::Send(self.local));
            self.send_media();
        }
    }

    pub fn set_privacy(&mut self, privacy: Privacy) {
        self.privacy = privacy;
        if self.available {
            self.chosen = true;
            self.command(["PRIVACY", privacy.name()]);
        }
    }

    /// The network of this device has changed.
    pub fn restart(&mut self) {
        if self.active.is_some() {
            self.order(Order::Restart);
        }
    }

    // --- a call between two ---

    fn wait_for_ice(&mut self, waiting: Waiting) {
        self.waiting = Some((waiting, Instant::now()));
        if self.ice.as_ref().is_some_and(|(_, until)| *until > Instant::now()) {
            self.go_on();
        } else {
            self.ice = None;
            self.command(["ICE"]);
        }
    }

    /// The ICE servers are known, or there are none.
    fn go_on(&mut self) {
        let Some((waiting, _)) = self.waiting.take() else { return };
        let ice = self.ice.as_ref().map(|(ice, _)| ice.clone()).unwrap_or_default();
        let Some(active) = self.active.clone() else { return };
        self.order(Order::Begin { ice, encrypted: self.keys.is_some() });
        self.order(Order::Send(self.local));
        let other = Participant {
            sid: OTHER.into(),
            nick: active.peer.clone(),
            audio: true,
            video: active.video,
            ..Participant::default()
        };
        self.participants.insert(OTHER.into(), other);
        match waiting {
            Waiting::Place => {
                self.ring_until = Some(Instant::now() + Duration::from_secs(self.info.ring_timeout + 5));
                self.order(Order::Connect { link: OTHER.into(), polite: false });
            }
            Waiting::Accept { mut offer } => {
                if self.keys.is_some() {
                    if !self.agree(&active.id, false, &offer) {
                        return;
                    }
                } else {
                    self.order(Order::Plain { link: OTHER.into() });
                }
                strip_keys(&mut offer);
                self.order(Order::Answer { link: OTHER.into(), offer });
                for payload in self.early.remove(&active.id).unwrap_or_default() {
                    self.order(Order::Signal { link: OTHER.into(), payload });
                }
                self.send_media();
            }
        }
    }

    fn on_description(&mut self, id: &str, answer: bool, mut payload: Value) {
        if self.keys.is_some() && !self.agree(id, answer, &payload) {
            return;
        }
        if answer && let Some(active) = &mut self.active {
            self.ring_until = None;
            if active.status == Status::Outgoing {
                active.status = Status::Connecting;
            }
        }
        strip_keys(&mut payload);
        self.order(Order::Signal { link: OTHER.into(), payload });
    }

    /// Takes the keys of the other side in an offer or answer. Returns whether
    /// the call goes on.
    fn agree(&mut self, id: &str, answer: bool, payload: &Value) -> bool {
        let key = payload["key"].as_str().filter(|key| is_key(key));
        let known = self.public.get(OTHER);
        let Some(key) = key else {
            // What was encrypted once never goes on without it.
            if known.is_some() {
                return true;
            }
            if self.info.policy == Policy::Required {
                return self.refuse("peer-cannot-encrypt");
            }
            self.order(Order::Plain { link: OTHER.into() });
            return true;
        };
        if known.is_some_and(|known| known == key) {
            return true;
        }
        if known.is_some() {
            return self.refuse("encryption-failed");
        }
        let Some(kem) = kem_in(payload) else { return self.refuse("peer-cannot-encrypt") };
        let Some(keys) = &mut self.keys else { return false };
        if answer {
            keys.sent_key(key);
        }
        let Ok(reply) = keys.receive(key, &kem) else { return self.refuse("encryption-failed") };
        self.public.insert(OTHER.into(), key.to_owned());
        if let Some(active) = &mut self.active {
            active.encrypted = true;
        }
        self.update_code();
        if !answer {
            self.kem_reply = reply;
        } else if let Some(reply) = reply {
            self.send_direct_kem(id, &reply);
        }
        self.link_keys(OTHER)
    }

    fn send_direct_kem(&mut self, id: &str, kem: &Kem) {
        let Some(peer) = self.active.as_ref().map(|active| active.peer.clone()) else { return };
        self.frame(&peer, Kind::Key, id, Some(&json!({ "kem": kem })), &[]);
    }

    fn on_direct_kem(&mut self, id: &str, kem: &Kem) {
        let Some(key) = self.public.get(OTHER).cloned() else { return };
        let Some(keys) = &mut self.keys else { return };
        match keys.receive(&key, kem) {
            Ok(reply) => {
                if let Some(reply) = reply {
                    self.send_direct_kem(id, &reply);
                }
                self.link_keys(OTHER);
            }
            Err(_) => {
                self.refuse("encryption-failed");
            }
        }
    }

    /// Ends the call because of its encryption.
    fn refuse(&mut self, problem: &str) -> bool {
        self.problem(problem);
        self.hang_up("e2ee");
        false
    }

    /// Gives the transport the keys of a direct connection, once they are
    /// agreed. Returns whether the call goes on.
    fn link_keys(&mut self, sid: &str) -> bool {
        let Some((key, keys)) = self.public.get(sid).zip(self.keys.as_mut()) else { return true };
        if self.linked.contains(sid) || !keys.ready(key) {
            return true;
        }
        match keys.link(key) {
            Ok((send, receive)) => {
                self.linked.insert(sid.to_owned());
                self.order(Order::Keys { link: sid.to_owned(), send, receive });
                true
            }
            Err(_) if sid == OTHER => self.refuse("encryption-failed"),
            Err(_) => {
                self.problem("encryption-failed");
                true
            }
        }
    }

    // --- keys ---

    /// Makes the keys for a call. Returns whether it goes on.
    fn make_keys(&mut self, id: &str) -> bool {
        if self.info.policy == Policy::Off {
            return true;
        }
        if self.keys.is_none() {
            self.keys = CallKeys::new(id).ok();
        }
        if self.keys.is_none() && self.info.policy == Policy::Required {
            self.problem("encryption-failed");
            self.finish("e2ee");
            return false;
        }
        true
    }

    fn update_code(&mut self) {
        let Some(active) = &mut self.active else { return };
        active.code =
            self.keys.as_ref().filter(|_| active.encrypted).map(|keys| {
                safety_code(self.public.values().map(String::as_str).chain([keys.public.as_str()]))
            });
    }

    // --- the transport ---

    pub fn event(&mut self, event: Event) {
        let Some(active) = self.active.clone() else { return };
        match event {
            Event::Signal { link, kind, mut payload } => {
                let Some(to) = self.participants.get(&link).map(|it| it.nick.clone()) else { return };
                let (kind, mut extra) = match kind {
                    SignalKind::Offer => (Kind::Offer, vec![]),
                    SignalKind::Answer => (Kind::Answer, vec![]),
                    SignalKind::Candidate => (Kind::Candidate, vec![]),
                };
                if !active.group && kind != Kind::Candidate {
                    if let Some(keys) = &self.keys {
                        payload["key"] = json!(keys.public);
                        if kind == Kind::Offer {
                            payload["kem"] = json!({ "ek": keys.ek() });
                        } else if let Some(reply) = self.kem_reply.take() {
                            payload["kem"] = json!(reply);
                        }
                    }
                    if kind == Kind::Offer && std::mem::take(&mut self.first_offer) {
                        extra.push((frames::MEDIA, if active.video { "video" } else { "audio" }));
                    }
                }
                self.frame(&to, kind, &active.id, Some(&payload), &extra);
            }
            Event::Link { link, state } => {
                if let Some(participant) = self.participants.get_mut(&link) {
                    participant.connected = state == LinkState::Connected;
                }
                // A call in a channel works as long as one connection does.
                let any = self.participants.values().any(|it| it.connected);
                if state == LinkState::Connected || !any {
                    self.on_state(state);
                }
            }
            Event::Server(state) => {
                if state == LinkState::Connected {
                    for participant in self.participants.values_mut() {
                        participant.connected = true;
                    }
                }
                self.on_state(state);
            }
            Event::Undecipherable { .. } => self.problem("encryption-failed"),
        }
    }

    fn on_state(&mut self, state: LinkState) {
        let Some(active) = &mut self.active else { return };
        let (id, group, since) = (active.id.clone(), active.group, active.since);
        match state {
            LinkState::Connected if active.status != Status::Connected => {
                active.status = Status::Connected;
                self.ring_until = None;
                if since == 0 {
                    active.since = time::now();
                    self.send_media();
                }
                if group {
                    self.command(["STATE", &id, "conn=ok"]);
                }
            }
            LinkState::Reconnecting if active.status == Status::Connected => {
                active.status = Status::Reconnecting;
                if group {
                    self.command(["STATE", &id, "conn=reconnecting"]);
                }
            }
            LinkState::Failed if active.mode == Mode::Server => {
                self.hang_up(if since == 0 { "server-unavailable" } else { "lost" });
            }
            _ => {}
        }
    }

    /// Time passes: about once every second.
    pub fn tick(&mut self, now: Instant) {
        if let Some((_, since)) = &self.waiting
            && now.saturating_duration_since(*since) > ICE_PATIENCE
        {
            self.go_on();
        }
        if self.ring_until.is_some_and(|until| now > until) {
            self.hang_up("unanswered");
        }
        self.tick_keys(now);
    }

    fn tick_keys(&mut self, now: Instant) {
        let Some(keys) = &self.keys else { return };
        let late: Vec<String> =
            self.public.iter().filter(|(_, key)| keys.late(key, now)).map(|(sid, _)| sid.clone()).collect();
        for sid in late {
            if sid == OTHER {
                self.refuse("encryption-failed");
            } else if self.linked.insert(sid) {
                // (Said once: nothing of them will ever be heard.)
                self.problem("encryption-failed");
            }
        }
        self.tick_group(now);
    }

    /// What this person sends, for the others.
    fn send_media(&mut self) {
        let Some(active) = self.active.clone() else { return };
        let on = |on| if on { "on" } else { "off" };
        let flags = |screen| {
            let Local { audio, video, .. } = self.local;
            format!("audio={},video={},screen={screen}", on(audio), on(video))
        };
        let named = flags(if self.local.screen { SCREEN } else { "off" });
        if active.group {
            if active.id.is_empty() {
                return;
            }
            let state = flags(on(self.local.screen));
            self.command(["STATE", &active.id, &state]);
        } else if active.status == Status::Outgoing {
            return;
        }
        if active.mode != Mode::Server {
            let nicks: Vec<String> = self.participants.values().map(|it| it.nick.clone()).collect();
            for nick in nicks {
                self.frame(&nick, Kind::Media, &active.id, None, &[(frames::MEDIA, &named)]);
            }
        }
    }

    // --- the end ---

    fn forget(&mut self, id: &str) {
        self.offers.remove(id);
        self.early.remove(id);
        self.assembler.forget(id);
    }

    /// Something does not ring any more.
    fn dismiss(&mut self, id: &str) {
        self.forget(id);
        self.ringing.retain(|ringing| ringing.id != id);
    }

    fn finish(&mut self, reason: &str) {
        let Some(active) = self.active.take() else { return };
        self.group.give_up(&active.id);
        if active.status == Status::Outgoing && !active.group {
            self.tried = Some((active.peer.clone(), Instant::now()));
        }
        self.assembler.forget(&active.id);
        self.local = Local::default();
        self.participants.clear();
        self.waiting = None;
        self.ring_until = None;
        self.keys = None;
        self.public.clear();
        self.linked.clear();
        self.kem_reply = None;
        self.early.clear();
        self.order(Order::End);
        self.out.push_back(Output::Ended { peer: active.peer, reason: reason.to_owned() });
    }
}

fn is_offer(payload: &Value) -> bool {
    payload["type"] == "offer" && payload["sdp"].as_str().is_some_and(|sdp| !sdp.is_empty())
}

fn kem_in(payload: &Value) -> Option<Kem> {
    let kem: Kem = serde_json::from_value(payload.get("kem")?.clone()).ok()?;
    let fits = |text: &Option<String>| text.as_ref().is_none_or(|text| text.len() <= 2200);
    (kem != Kem::default() && fits(&kem.ek) && fits(&kem.ct)).then_some(kem)
}

fn strip_keys(payload: &mut Value) {
    if let Some(map) = payload.as_object_mut() {
        map.remove("key");
        map.remove("kem");
    }
}

fn info_in(info: &Value) -> Info {
    let level = |name: &str, or| match info[name].as_str() {
        Some("member") => Level::Member,
        Some("voice") => Level::Voice,
        Some("op") => Level::Op,
        _ => or,
    };
    Info {
        group: info["group"] != false,
        ring_timeout: info["ringTimeout"].as_u64().unwrap_or(45).min(3600),
        start_level: level("startLevel", Level::Member),
        moderate_level: level("moderateLevel", Level::Op),
        screen_share: info["screenShare"] != false,
        policy: match info["e2ee"].as_str() {
            Some("off") => Policy::Off,
            Some("required") => Policy::Required,
            _ => Policy::Optional,
        },
    }
}

/// The reason for a person behind a code of the server.
fn problem_of(code: &str) -> &'static str {
    match code {
        "ACCOUNT_REQUIRED" => "account-required",
        "NOT_PERMITTED" => "not-permitted",
        "CALL_FULL" => "full",
        "BANNED_FROM_CALL" => "banned",
        "SFU_UNAVAILABLE" => "server-unavailable",
        "RATE_LIMITED" => "rate-limited",
        "NO_SUCH_CALL" | "CALL_ENDED" => "no-such-call",
        "NOT_ON_CHANNEL" => "not-on-channel",
        "CALL_UNAVAILABLE" => "unavailable",
        "USER_NOT_ON_CHANNEL" => "user-not-on-channel",
        "MUTED" => "muted",
        "CALL_LIMIT" => "limit",
        "E2EE_REQUIRED" => "encryption-required",
        "CALL_NOT_ALLOWED" => "not-allowed",
        "RELAY_UNAVAILABLE" => "relay-unavailable",
        _ => "error",
    }
}
