//! A call through a media server: one connection for what we send, and one for
//! everything of the others.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use serde_json::Value;
use str0m::change::{SdpAnswer, SdpOffer, SdpPendingOffer};
use str0m::media::{Direction, MediaKind, Mid};
use str0m::{Candidate, Input};
use tokio::sync::mpsc;
use tokio::task::AbortHandle;

use crate::livekit::{
    AddTrack, Ask, Description, GCM, Join, Layer, Leave, Mute, PUBLISHER, Participant, Ping, SUBSCRIBER,
    Tell, Trickle, Unpublished, talk,
};
use crate::model::{Event, Frame, FromNet, Ice, IceServer, LinkState, Local, Source};
use crate::net::{Network, News};
use crate::peer::{Connection, Report, candidate, first_mid, frame, input};
use crate::seal::Ring;

/// How long the server may take to confirm a track, or to connect at all.
const PATIENCE: Duration = Duration::from_secs(5);
const CONNECT: Duration = Duration::from_secs(20);

/// The waits between attempts to come back.
const AGAIN: [u64; 6] = [0, 1, 2, 4, 8, 15];

const SOURCES: [Source; 4] = [Source::Microphone, Source::Camera, Source::Screen, Source::ScreenAudio];

/// The names of LiveKit for them.
const fn number(source: Source) -> i32 {
    match source {
        Source::Camera => 1,
        Source::Microphone => 2,
        Source::Screen => 3,
        Source::ScreenAudio => 4,
    }
}

#[derive(Debug)]
pub(crate) enum Heard {
    Tell(Option<Tell>),
    /// For the connection with this number.
    Network(usize, News),
}

/// Something we send.
#[derive(Debug)]
struct Sent {
    source: Source,
    mid: Mid,
    cid: String,
    /// The name that the server gave it.
    sid: Option<String>,
    muted: bool,
    since: Instant,
}

/// Everything that is new after each connect.
#[derive(Debug)]
struct Room {
    publisher: Connection,
    subscriber: Connection,
    /// Each connection has sockets of its own: the server may use the same
    /// address for both, and then nothing else tells them apart.
    networks: [Network; 2],
    pending: Option<SdpPendingOffer>,
    offers: u32,
    /// The first part of each description.
    mids: [Option<String>; 2],
    /// Candidates that came before the description.
    queued: [Vec<Value>; 2],
    described: [bool; 2],
    sent: Vec<Sent>,
    /// Lines whose track ended; the server has to hear of it.
    ended: Vec<Mid>,
    /// Who sends which track.
    tracks: HashMap<String, (String, Source)>,
    /// Which track comes on which line.
    lines: HashMap<Mid, String>,
    /// Which track came last on a line, even if it has ended.
    used: HashMap<Mid, String>,
    injected: Vec<u8>,
    ping: Duration,
    pinged: Instant,
}

/// The connection to a media server. It comes back by itself for a while.
#[derive(Debug)]
pub(crate) struct Server {
    url: String,
    token: String,
    encrypted: bool,
    relay_only: bool,
    max: u64,
    pub(crate) ring: Ring,
    asks: mpsc::UnboundedSender<Ask>,
    tells: mpsc::UnboundedReceiver<Option<Tell>>,
    task: AbortHandle,
    room: Option<Room>,
    begun: Instant,
    state: Option<LinkState>,
    was_connected: bool,
    attempt: usize,
    again: Option<Instant>,
    /// Given up.
    failed: bool,
    tracks: u32,
    pub(crate) bitrate: u64,
    garbled: HashMap<String, u32>,
}

fn open(
    url: &str,
    token: &str,
) -> (mpsc::UnboundedSender<Ask>, mpsc::UnboundedReceiver<Option<Tell>>, AbortHandle) {
    let (asks, take) = mpsc::unbounded_channel();
    let (tell, tells) = mpsc::unbounded_channel();
    let task = tokio::spawn(talk(url.to_owned(), token.to_owned(), take, tell)).abort_handle();
    (asks, tells, task)
}

impl Server {
    pub(crate) fn new(
        url: String,
        token: String,
        encrypted: bool,
        relay_only: bool,
        max: u64,
        ring: Ring,
    ) -> Self {
        let (asks, tells, task) = open(&url, &token);
        Self {
            url,
            token,
            encrypted,
            relay_only,
            max,
            ring,
            asks,
            tells,
            task,
            room: None,
            begun: Instant::now(),
            state: None,
            was_connected: false,
            attempt: 0,
            again: None,
            failed: false,
            tracks: 0,
            bitrate: 0,
            garbled: HashMap::new(),
        }
    }

    /// Waits for the server or the network. Can be dropped at any time.
    pub(crate) async fn next(&mut self) -> Heard {
        let tells = &mut self.tells;
        let tell = async {
            match tells.recv().await {
                Some(tell) => tell,
                // (The end was reported already.)
                None => std::future::pending().await,
            }
        };
        let Some(room) = &mut self.room else { return Heard::Tell(tell.await) };
        let [one, two] = &mut room.networks;
        tokio::select! {
            tell = tell => Heard::Tell(tell),
            news = one.next() => Heard::Network(0, news),
            news = two.next() => Heard::Network(1, news),
        }
    }

    pub(crate) async fn take(&mut self, heard: Heard) {
        match heard {
            Heard::Tell(tell) => self.tell(tell).await,
            Heard::Network(index, News::Way(way)) => self.add_way(index, &way),
            Heard::Network(index, News::Packet { to, from, data }) => {
                let Some(room) = &mut self.room else { return };
                if let Some(input) = input(from, to, &data) {
                    room.connection(index).input(input);
                }
            }
        }
    }

    fn ask(&self, ask: Ask) {
        let _ = self.asks.send(ask);
    }

    async fn tell(&mut self, tell: Option<Tell>) {
        let Some(tell) = tell else { return self.lost() };
        match tell {
            Tell::Join(join) => {
                let ice = Ice {
                    servers: join
                        .ice_servers
                        .iter()
                        .map(|it| IceServer {
                            urls: it.urls.clone(),
                            username: it.username.clone(),
                            credential: it.credential.clone(),
                        })
                        .collect(),
                    policy: if self.relay_only { "relay".into() } else { String::new() },
                    max_bitrate_kbps: None,
                };
                let networks = [Network::open(&ice).await, Network::open(&ice).await];
                self.room = Some(Room::new(&join, self.max, networks));
            }
            Tell::Leave(leave) => {
                tracing::info!("the media server ends the connection ({})", leave.reason);
                if leave.action == 0 {
                    self.attempt = AGAIN.len();
                }
                self.lost();
            }
            other => {
                let Some(room) = &mut self.room else { return };
                room.tell(other, &self.asks);
            }
        }
    }

    /// Tries again, or gives up.
    fn lost(&mut self) {
        if self.again.is_some() || self.failed {
            return;
        }
        self.task.abort();
        let tries = if self.was_connected { AGAIN.len() } else { 2 };
        match AGAIN.get(self.attempt).filter(|_| self.attempt < tries) {
            Some(&wait) => {
                self.again = Some(Instant::now() + Duration::from_secs(wait));
                self.attempt += 1;
            }
            None => self.failed = true,
        }
        self.room = None;
    }

    fn add_way(&mut self, index: usize, way: &Candidate) {
        let Some(room) = &mut self.room else { return };
        if let Some(text) = room.connection(index).add_way(way.clone()) {
            let mid = room.mids[index].as_deref().or(Some("0"));
            let candidate = candidate(&text, mid).to_string();
            let target = if index == 0 { PUBLISHER } else { SUBSCRIBER };
            let _ = self.asks.send(Ask::Trickle(Trickle { candidate, target }));
        }
    }

    /// Publishes what is to be sent, and ends what is not.
    fn publish(&mut self, local: Local) {
        let Some(room) = &mut self.room else { return };
        let now = Instant::now();
        let mut ended: Vec<Mid> = Vec::new();
        room.sent.retain(|sent| {
            let wanted = match sent.source {
                // A moderator's mute takes the track away.
                Source::Microphone => !local.muted,
                Source::Camera => local.video,
                Source::Screen | Source::ScreenAudio => local.screen,
            };
            // (A server that has not confirmed it may not have wanted it yet.)
            let keep = wanted && (sent.sid.is_some() || now.duration_since(sent.since) < PATIENCE);
            if !keep {
                ended.push(sent.mid);
            }
            keep
        });
        room.ended.extend(ended);
        for sent in &mut room.sent {
            if sent.source == Source::Microphone
                && sent.muted == local.audio
                && let Some(sid) = &sent.sid
            {
                sent.muted = !local.audio;
                let _ = self.asks.send(Ask::Mute(Mute { sid: sid.clone(), muted: sent.muted }));
            }
        }
        if room.pending.is_some() {
            return;
        }
        let mut api = room.publisher.rtc.sdp_api();
        for mid in room.ended.drain(..) {
            api.set_direction(mid, Direction::Inactive);
        }
        for source in SOURCES {
            let wanted = match source {
                Source::Microphone => local.audio && !local.muted,
                Source::Camera => local.video,
                Source::Screen | Source::ScreenAudio => local.screen,
            };
            if !wanted || room.sent.iter().any(|sent| sent.source == source) {
                continue;
            }
            self.tracks += 1;
            let cid = format!("ferrix-{}", self.tracks);
            let kind = if source.is_video() { MediaKind::Video } else { MediaKind::Audio };
            let mid =
                api.add_media(kind, Direction::SendOnly, Some("ferrix".into()), Some(cid.clone()), None);
            let (width, height) = if source.is_video() { (1280, 720) } else { (0, 0) };
            let layer =
                Layer { quality: 2, width, height, bitrate: u32::try_from(self.max).unwrap_or(u32::MAX) };
            let _ = self.asks.send(Ask::AddTrack(AddTrack {
                cid: cid.clone(),
                kind: i32::from(source.is_video()),
                width,
                height,
                disable_dtx: source == Source::ScreenAudio,
                source: number(source),
                layers: if source.is_video() { vec![layer] } else { vec![] },
                disable_red: true,
                encryption: if self.encrypted { GCM } else { 0 },
            }));
            room.sent.push(Sent { source, mid, cid, sid: None, muted: false, since: now });
        }
        let Some((offer, pending)) = api.apply() else { return };
        room.pending = Some(pending);
        room.offers += 1;
        let sdp = offer.to_sdp_string();
        room.mids[0] = first_mid(&sdp).map(str::to_owned);
        let _ = self.asks.send(Ask::Offer(Description { kind: "offer".into(), sdp, id: room.offers }));
    }

    pub(crate) fn send(&mut self, frame: &Frame) {
        let Some(room) = &mut self.room else { return };
        let Some(sent) = room.sent.iter().find(|sent| sent.source == frame.source) else { return };
        let video = frame.source.is_video();
        let data = if self.encrypted { self.ring.seal(&frame.data, video) } else { Some(frame.data.clone()) };
        if let Some(data) = data {
            room.publisher.write(sent.mid, frame.source, frame.time, data);
        }
    }

    pub(crate) fn need_picture(&mut self, who: &str, source: Source) {
        let Some(room) = &mut self.room else { return };
        let wanted =
            |track: &String| room.tracks.get(track).is_some_and(|(from, of)| from == who && *of == source);
        let mids: Vec<Mid> =
            room.lines.iter().filter(|(_, track)| wanted(track)).map(|(mid, _)| *mid).collect();
        for mid in mids {
            room.subscriber.need_picture(mid);
        }
    }

    pub(crate) fn restart(&mut self) {
        if self.was_connected {
            self.attempt = 0;
            self.lost();
        }
    }

    pub(crate) fn wake(&self) -> Option<Instant> {
        self.room.as_ref().map(|room| room.publisher.wake.min(room.subscriber.wake))
    }

    /// Everything that follows from what just happened.
    pub(crate) fn settle(&mut self, local: Local, events: &mut Vec<Event>, media: &mut Vec<FromNet>) {
        let now = Instant::now();
        if self.again.is_some_and(|at| now >= at) {
            self.again = None;
            self.begun = now;
            (self.asks, self.tells, self.task) = open(&self.url, &self.token);
        } else if self.again.is_none()
            && !self.failed
            && self.state != Some(LinkState::Connected)
            && now - self.begun > CONNECT
        {
            self.lost();
        }
        self.publish(local);
        let mut state = match &self.room {
            _ if self.state == Some(LinkState::Connected) && self.room.is_none() => {
                Some(LinkState::Reconnecting)
            }
            None if self.failed => Some(LinkState::Failed),
            _ => None,
        };
        if let Some(room) = &mut self.room {
            if now.duration_since(room.pinged) >= room.ping {
                room.pinged = now;
                let _ = self.asks.send(Ask::Ping(Ping { timestamp: ferrix_irc::time::now() }));
            }
            for connection in [&mut room.publisher, &mut room.subscriber] {
                if connection.wake <= now {
                    connection.input(Input::Timeout(now));
                }
            }
            for report in room.publisher.drain(&room.networks[0]) {
                match report {
                    Report::Bitrate(bitrate) => self.bitrate = bitrate,
                    Report::NeedPicture(mid) => {
                        media.extend(
                            room.sent
                                .iter()
                                .find(|it| it.mid == mid)
                                .map(|it| FromNet::NeedPicture(it.source)),
                        );
                    }
                    Report::State(LinkState::Connected) => {
                        media.extend([Source::Camera, Source::Screen].map(FromNet::NeedPicture));
                    }
                    Report::State(LinkState::Failed) => state = Some(LinkState::Reconnecting),
                    _ => {}
                }
            }
            for report in room.subscriber.drain(&room.networks[1]) {
                match report {
                    Report::State(new) => state = Some(new),
                    Report::Media(data) => {
                        let Some((who, source)) =
                            room.lines.get(&data.mid).and_then(|it| room.tracks.get(it))
                        else {
                            continue;
                        };
                        let content = frame(&data, *source, |sealed, video| {
                            if self.encrypted {
                                self.ring.open(who, sealed, video, &room.injected)
                            } else {
                                Some(sealed.to_vec())
                            }
                        });
                        let garbled = self.garbled.entry(who.clone()).or_default();
                        if let Some(frame) = content {
                            *garbled = 0;
                            if !data.contiguous && source.is_video() {
                                room.subscriber.need_picture(data.mid);
                            }
                            media.push(FromNet::Frame { who: who.clone(), frame, gap: !data.contiguous });
                        } else if self.ring.knows(who) && !data.data.ends_with(&room.injected) {
                            *garbled += 1;
                            if *garbled == 100 {
                                events.push(Event::Undecipherable { link: who.clone() });
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        if let Some(mut state) = state
            && self.state != Some(state)
        {
            if state == LinkState::Connected {
                self.was_connected = true;
                self.attempt = 0;
            } else if !self.failed {
                // (A broken connection is made anew, from the beginning.)
                state = LinkState::Reconnecting;
                self.lost();
            }
            if self.state != Some(state) {
                self.state = Some(state);
                events.push(Event::Server(state));
            }
        }
    }

    pub(crate) fn close(mut self) -> Ring {
        self.ask(Ask::Leave(Leave { reason: 1, action: 0 }));
        if let Some(room) = &mut self.room {
            room.publisher.close(&room.networks[0]);
            room.subscriber.close(&room.networks[1]);
        }
        // (The task ends by itself, after it has said goodbye.)
        self.ring
    }
}

impl Room {
    fn new(join: &Join, max: u64, networks: [Network; 2]) -> Self {
        let mut room = Self {
            publisher: Connection::new(max),
            subscriber: Connection::new(max),
            networks,
            pending: None,
            offers: 0,
            mids: [None, None],
            queued: [vec![], vec![]],
            described: [false; 2],
            sent: vec![],
            ended: vec![],
            tracks: HashMap::new(),
            lines: HashMap::new(),
            used: HashMap::new(),
            injected: join.sif_trailer.clone(),
            ping: Duration::from_secs(u64::try_from(join.ping_interval).unwrap_or(0).clamp(3, 60)),
            pinged: Instant::now(),
        };
        room.update(&join.others);
        room
    }

    fn update(&mut self, participants: &[Participant]) {
        for participant in participants {
            for track in &participant.tracks {
                let source = SOURCES.into_iter().find(|it| number(*it) == track.source).unwrap_or(
                    // (Other programs may not say where it is from.)
                    if track.kind == 1 { Source::Camera } else { Source::Microphone },
                );
                self.tracks.insert(track.sid.clone(), (participant.identity.clone(), source));
            }
        }
    }

    fn tell(&mut self, tell: Tell, asks: &mpsc::UnboundedSender<Ask>) {
        match tell {
            Tell::Update(update) => self.update(&update.participants),
            Tell::Published(published) => {
                let sent = self.sent.iter_mut().find(|sent| sent.cid == published.cid);
                if let (Some(sent), Some(track)) = (sent, published.track) {
                    sent.sid = Some(track.sid);
                }
            }
            Tell::Unpublished(Unpublished { sid }) => {
                self.sent.retain(|sent| {
                    let gone = sent.sid.as_ref() == Some(&sid);
                    if gone {
                        self.ended.push(sent.mid);
                    }
                    !gone
                });
            }
            Tell::Trickle(trickle) => {
                let Ok(candidate) = serde_json::from_str::<Value>(&trickle.candidate) else { return };
                let index = usize::from(trickle.target == SUBSCRIBER);
                if self.described[index] {
                    self.connection(index).add_remote(&candidate);
                } else if self.queued[index].len() < 64 {
                    self.queued[index].push(candidate);
                }
            }
            Tell::Answer(answer) => {
                let Some(pending) = self.pending.take() else { return };
                let taken = SdpAnswer::from_sdp_string(&answer.sdp)
                    .map_err(Into::into)
                    .and_then(|answer| self.publisher.rtc.sdp_api().accept_answer(pending, answer));
                match taken {
                    Ok(()) => self.described(0),
                    Err(error) => tracing::warn!("the media server answered something strange: {error}"),
                }
            }
            Tell::Offer(offer) => {
                let lines = tracks(&offer.sdp);
                for (mid, track) in &lines {
                    // The server uses a line again for another track. What is
                    // known of the old one (the numbers of its packets, above
                    // all) would make the new one look outdated.
                    if self.used.insert(*mid, track.clone()).is_some_and(|old| old != *track) {
                        self.subscriber.rtc.direct_api().remove_media(*mid);
                    }
                }
                let answer = SdpOffer::from_sdp_string(&offer.sdp)
                    .map_err(Into::into)
                    .and_then(|offer| self.subscriber.rtc.sdp_api().accept_offer(offer));
                match answer {
                    Ok(answer) => {
                        self.lines = lines;
                        let sdp = answer.to_sdp_string();
                        self.mids[1] = first_mid(&sdp).map(str::to_owned);
                        let answer = Description { kind: "answer".into(), sdp, id: offer.id };
                        let _ = asks.send(Ask::Answer(answer));
                        self.described(1);
                    }
                    Err(error) => tracing::warn!("the media server offered something strange: {error}"),
                }
            }
            Tell::Join(_) | Tell::Leave(_) => {}
        }
    }

    const fn connection(&mut self, index: usize) -> &mut Connection {
        if index == 0 { &mut self.publisher } else { &mut self.subscriber }
    }

    fn described(&mut self, index: usize) {
        self.described[index] = true;
        for candidate in std::mem::take(&mut self.queued[index]) {
            self.connection(index).add_remote(&candidate);
        }
    }
}

/// Which track comes on which line of a description.
fn tracks(sdp: &str) -> HashMap<Mid, String> {
    let mut out = HashMap::new();
    for part in sdp.split("\nm=").skip(1) {
        let value = |name: &str| part.lines().find_map(|line| line.strip_prefix(name)).map(str::trim);
        let track = value("a=msid:").and_then(|msid| msid.split(' ').nth(1));
        if let (Some(mid), Some(track)) = (value("a=mid:"), track) {
            out.insert(Mid::from(mid), track.to_owned());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_tracks_in_a_description() {
        let sdp = "v=0\r\na=group:BUNDLE 0 1\r\nm=application 9 x\r\na=mid:0\r\nm=audio 9 y\r\na=mid:1\r\na=msid:PA_x|s TR_y\r\n";
        assert_eq!(tracks(sdp), HashMap::from([(Mid::from("1"), "TR_y".to_owned())]));
    }
}
