//! One WebRTC connection, and how two people agree on it.

use std::net::SocketAddr;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use str0m::bwe::{Bitrate, BweKind};
use str0m::change::{SdpAnswer, SdpOffer, SdpPendingOffer};
use str0m::format::Codec;
use str0m::media::{Direction, Frequency, KeyframeRequestKind, MediaData, MediaKind, MediaTime, Mid};
use str0m::net::{Protocol, Receive};
use str0m::{Candidate, Event as RtcEvent, IceConnectionState, Input, Output, Rtc, RtcError};

use crate::model::{Event, Frame, FromNet, LinkState, SCREEN, SignalKind, Source};
use crate::net::Network;
use crate::seal::Cipher;

/// The stream that microphone and camera are in.
const CAMERA: &str = "ferrix";

/// How much is assumed to fit through at first.
const FIRST_BITRATE: u64 = 600_000;
/// More than this is never useful.
pub(crate) const MAX_BITRATE: u64 = 4_000_000;

/// How long a broken connection may take to come back by itself, and then
/// between attempts.
const RESTART_AFTER: Duration = Duration::from_secs(3);
const RESTART_AGAIN: Duration = Duration::from_secs(8);

/// Candidates that come before the description they belong to, at most.
const MAX_QUEUED: usize = 64;

/// What a connection reports, after the packets are gone.
#[derive(Debug)]
pub(crate) enum Report {
    State(LinkState),
    Media(Box<MediaData>),
    NeedPicture(Mid),
    Bitrate(u64),
}

/// A WebRTC connection.
#[derive(Debug)]
pub(crate) struct Connection {
    pub(crate) rtc: Rtc,
    /// The next time it wants to be woken up.
    pub(crate) wake: Instant,
    connected: bool,
}

impl Connection {
    /// `max` limits what is sent, in bits a second.
    pub(crate) fn new(max: u64) -> Self {
        let now = Instant::now();
        let mut rtc = Rtc::builder()
            .clear_codecs()
            .enable_opus(true, false)
            .enable_vp8(true)
            .enable_bwe(Some(Bitrate::bps(FIRST_BITRATE.min(max))))
            .set_reordering_size_audio(8)
            .set_reordering_timeout_audio(Some(Duration::from_millis(60)))
            .set_reordering_size_video(300)
            .build(now);
        rtc.bwe().set_bitrate(Bitrate::ZERO, Bitrate::bps(max));
        Self { rtc, wake: now, connected: false }
    }

    pub(crate) fn input(&mut self, input: Input<'_>) {
        if self.rtc.is_alive()
            && let Err(error) = self.rtc.handle_input(input)
        {
            tracing::warn!("a connection of the call broke: {error}");
            self.rtc.disconnect();
        }
    }

    /// Sends what there is to send, and says what happened.
    pub(crate) fn drain(&mut self, network: &Network) -> Vec<Report> {
        let mut out = Vec::new();
        while self.rtc.is_alive() {
            match self.rtc.poll_output() {
                Ok(Output::Timeout(wake)) => {
                    self.wake = wake;
                    return out;
                }
                Ok(Output::Transmit(packet)) => {
                    network.send(packet.source, packet.destination, &packet.contents);
                }
                Ok(Output::Event(event)) => out.extend(self.report(event)),
                Err(error) => {
                    tracing::warn!("a connection of the call broke: {error}");
                    self.rtc.disconnect();
                }
            }
        }
        self.wake = Instant::now() + Duration::from_secs(3600);
        if std::mem::take(&mut self.connected) {
            out.push(Report::State(LinkState::Failed));
        }
        out
    }

    fn report(&mut self, event: RtcEvent) -> Option<Report> {
        match event {
            RtcEvent::Connected => {
                self.connected = true;
                Some(Report::State(LinkState::Connected))
            }
            RtcEvent::IceConnectionStateChange(IceConnectionState::Disconnected) => {
                Some(Report::State(LinkState::Reconnecting))
            }
            RtcEvent::IceConnectionStateChange(
                IceConnectionState::Connected | IceConnectionState::Completed,
            ) if self.connected => Some(Report::State(LinkState::Connected)),
            RtcEvent::MediaData(data) => Some(Report::Media(Box::new(data))),
            RtcEvent::KeyframeRequest(request) => Some(Report::NeedPicture(request.mid)),
            RtcEvent::EgressBitrateEstimate(
                BweKind::Twcc { estimate, .. } | BweKind::Remb { estimate, .. },
            ) => Some(Report::Bitrate(estimate.as_u64())),
            _ => None,
        }
    }

    /// Writes a frame that is encrypted already.
    pub(crate) fn write(&mut self, mid: Mid, source: Source, time: u64, data: Vec<u8>) {
        let codec = if source.is_video() { Codec::Vp8 } else { Codec::Opus };
        let clock = if source.is_video() { Frequency::NINETY_KHZ } else { Frequency::FORTY_EIGHT_KHZ };
        let Some(writer) = self.rtc.writer(mid) else { return };
        let Some(pt) = writer.payload_params().find(|it| it.spec().codec == codec).map(|it| it.pt()) else {
            return;
        };
        if let Err(error) = writer.write(pt, Instant::now(), MediaTime::new(time, clock), data) {
            tracing::debug!("a frame was not sent: {error}");
        }
    }

    pub(crate) fn need_picture(&mut self, mid: Mid) {
        if let Some(mut writer) = self.rtc.writer(mid)
            && writer.is_request_keyframe_possible(KeyframeRequestKind::Pli)
        {
            let _ = writer.request_keyframe(None, KeyframeRequestKind::Pli);
        }
    }

    /// Takes a way to us, and returns it for the other side.
    pub(crate) fn add_way(&mut self, way: Candidate) -> Option<String> {
        self.rtc.add_local_candidate(way).map(Candidate::to_sdp_string)
    }

    /// Takes a way to the other side, as browsers write it.
    pub(crate) fn add_remote(&mut self, candidate: &Value) {
        let text = candidate["candidate"].as_str().unwrap_or_default();
        // (An empty one says that there are no more.)
        if text.is_empty() {
            return;
        }
        match Candidate::from_sdp_string(text) {
            Ok(candidate) => self.rtc.add_remote_candidate(candidate),
            // (Browsers hide addresses behind names that only work at home.)
            Err(error) => tracing::debug!("a way is not understood: {error}"),
        }
    }

    pub(crate) fn close(&mut self, network: &Network) {
        if self.rtc.close().is_ok() {
            self.drain(network);
        }
    }
}

/// A packet for whichever connection takes it.
pub(crate) fn input(from: SocketAddr, to: SocketAddr, data: &[u8]) -> Option<Input<'_>> {
    let contents = data.try_into().ok()?;
    let packet = Receive { proto: Protocol::Udp, source: from, destination: to, contents };
    Some(Input::Receive(Instant::now(), packet))
}

/// The name of the first part of a description. All parts share one way, so
/// candidates belong to it.
pub(crate) fn first_mid(sdp: &str) -> Option<&str> {
    sdp.lines().find_map(|line| line.strip_prefix("a=mid:")).map(str::trim)
}

pub(crate) fn candidate(text: &str, mid: Option<&str>) -> Value {
    json!({ "candidate": text, "sdpMid": mid, "sdpMLineIndex": 0 })
}

/// The frame in what came, if it could be decrypted.
pub(crate) fn frame(
    data: &MediaData,
    source: Source,
    open: impl FnOnce(&[u8], bool) -> Option<Vec<u8>>,
) -> Option<Frame> {
    let clock = if source.is_video() { Frequency::NINETY_KHZ } else { Frequency::FORTY_EIGHT_KHZ };
    let content = open(&data.data, source.is_video())?;
    Some(Frame { source, data: content, time: data.time.rebase(clock).numer() })
}

/// The connection to one other participant.
///
/// Both sides may ask for changes at any time. If they do at once, the polite
/// one gives way, and asks again afterwards.
#[derive(Debug)]
pub(crate) struct Link {
    pub(crate) name: String,
    connection: Connection,
    pub(crate) cipher: Cipher,
    polite: bool,
    /// Our offer, until the answer comes.
    pending: Option<SdpPendingOffer>,
    /// Whether the other side has described itself.
    described: bool,
    mid: Option<String>,
    queued: Vec<Value>,
    /// Where microphone, camera, screen and its sound go.
    lines: [Option<Mid>; 4],
    /// Lines that only the other side uses, for its screen.
    theirs: Vec<(Mid, Source)>,
    /// Whether the screen is to be sent.
    screen: bool,
    restart: bool,
    /// When the connection broke, or was last asked to come back.
    broken: Option<Instant>,
    pub(crate) state: Option<LinkState>,
    pub(crate) bitrate: u64,
    /// Frames in a row that could not be decrypted.
    garbled: u32,
}

const fn slot(source: Source) -> usize {
    match source {
        Source::Microphone => 0,
        Source::Camera => 1,
        Source::Screen => 2,
        Source::ScreenAudio => 3,
    }
}

const SOURCES: [Source; 4] = [Source::Microphone, Source::Camera, Source::Screen, Source::ScreenAudio];

impl Link {
    pub(crate) fn new(name: &str, polite: bool, max: u64) -> Self {
        Self {
            name: name.to_owned(),
            connection: Connection::new(max),
            cipher: Cipher::default(),
            polite,
            pending: None,
            described: false,
            mid: None,
            queued: Vec::new(),
            lines: [None; 4],
            theirs: Vec::new(),
            screen: false,
            restart: false,
            broken: None,
            state: None,
            bitrate: FIRST_BITRATE.min(max),
            garbled: 0,
        }
    }

    pub(crate) const fn wake(&self) -> Instant {
        self.connection.wake
    }

    pub(crate) fn accepts(&self, input: &Input<'_>) -> bool {
        self.connection.rtc.is_alive() && self.connection.rtc.accepts(input)
    }

    pub(crate) fn input(&mut self, input: Input<'_>) {
        self.connection.input(input);
    }

    /// Asks for what is missing, if nothing else is being negotiated.
    pub(crate) fn negotiate(&mut self, events: &mut Vec<Event>) {
        if self.pending.is_some() || !self.connection.rtc.is_alive() {
            return;
        }
        let ours = CAMERA.to_owned();
        let mut api = self.connection.rtc.sdp_api();
        // Both are there from the beginning, so that a camera can be turned on
        // without asking first.
        let wanted = [true, true, self.screen, self.screen];
        for (index, source) in SOURCES.into_iter().enumerate() {
            if !wanted[index] || self.lines[index].is_some() {
                continue;
            }
            let kind = if source.is_video() { MediaKind::Video } else { MediaKind::Audio };
            let (direction, stream) = match source {
                Source::Microphone | Source::Camera => (Direction::SendRecv, ours.clone()),
                _ => (Direction::SendOnly, SCREEN.to_owned()),
            };
            self.lines[index] = Some(api.add_media(kind, direction, Some(stream), None, None));
        }
        if std::mem::take(&mut self.restart) {
            api.ice_restart(true);
        }
        let Some((offer, pending)) = api.apply() else { return };
        self.pending = Some(pending);
        let sdp = offer.to_sdp_string();
        self.say(SignalKind::Offer, &sdp, events);
    }

    fn say(&mut self, kind: SignalKind, sdp: &str, events: &mut Vec<Event>) {
        self.mid = first_mid(sdp).map(str::to_owned);
        let what = if kind == SignalKind::Offer { "offer" } else { "answer" };
        let payload = json!({ "type": what, "sdp": sdp });
        events.push(Event::Signal { link: self.name.clone(), kind, payload });
    }

    /// Takes a description or a candidate of the other side.
    pub(crate) fn signal(&mut self, payload: &Value, events: &mut Vec<Event>) {
        let sdp = payload["sdp"].as_str().unwrap_or_default();
        let result = match payload["type"].as_str() {
            None if !self.described => {
                if self.queued.len() < MAX_QUEUED {
                    self.queued.push(payload.clone());
                }
                return;
            }
            None => return self.connection.add_remote(payload),
            Some("offer") => self.on_offer(sdp, events),
            Some("answer") => self.on_answer(sdp),
            Some(_) => return,
        };
        match result {
            Ok(()) => {
                self.described = true;
                for candidate in std::mem::take(&mut self.queued) {
                    self.connection.add_remote(&candidate);
                }
                self.negotiate(events);
            }
            Err(error) => tracing::warn!("a description is not accepted: {error}"),
        }
    }

    fn on_offer(&mut self, sdp: &str, events: &mut Vec<Event>) -> Result<(), RtcError> {
        if self.pending.is_some() {
            if !self.polite {
                // They take ours, and ask again.
                return Ok(());
            }
            // What we asked for is gone with it.
            self.pending = None;
            for line in &mut self.lines {
                if line.is_some_and(|mid| self.connection.rtc.media(mid).is_none()) {
                    *line = None;
                }
            }
        }
        let offer = SdpOffer::from_sdp_string(sdp)?;
        let answer = self.connection.rtc.sdp_api().accept_offer(offer)?;
        let known = |link: &Self, mid: Mid| {
            link.lines.contains(&Some(mid)) || link.theirs.iter().any(|(theirs, _)| *theirs == mid)
        };
        // The first of each kind are for microphone and camera. Whatever
        // comes later is a screen and its sound.
        for mid in mids(sdp) {
            let Some(kind) = self.connection.rtc.media(mid).map(|media| media.kind()) else { continue };
            if known(self, mid) {
                continue;
            }
            let (main, other) = if kind.is_video() {
                (Source::Camera, Source::Screen)
            } else {
                (Source::Microphone, Source::ScreenAudio)
            };
            match &mut self.lines[slot(main)] {
                line @ None => *line = Some(mid),
                Some(_) => self.theirs.push((mid, other)),
            }
        }
        self.say(SignalKind::Answer, &answer.to_sdp_string(), events);
        Ok(())
    }

    fn on_answer(&mut self, sdp: &str) -> Result<(), RtcError> {
        let Some(pending) = self.pending.take() else { return Ok(()) };
        let answer = SdpAnswer::from_sdp_string(sdp)?;
        self.connection.rtc.sdp_api().accept_answer(pending, answer)
    }

    pub(crate) fn add_way(&mut self, way: Candidate, events: &mut Vec<Event>) {
        if let Some(text) = self.connection.add_way(way)
            // (Otherwise it is in the description.)
            && self.mid.is_some()
        {
            let payload = candidate(&text, self.mid.as_deref());
            events.push(Event::Signal { link: self.name.clone(), kind: SignalKind::Candidate, payload });
        }
    }

    pub(crate) fn set_screen(&mut self, on: bool) {
        self.screen = on;
    }

    /// Looks for new ways, because the network has changed.
    pub(crate) fn restart(&mut self, events: &mut Vec<Event>) {
        if self.described {
            self.restart = true;
            self.broken = self.broken.map(|_| Instant::now() + RESTART_AGAIN - RESTART_AFTER);
            self.negotiate(events);
        }
    }

    pub(crate) fn tick(&mut self, now: Instant, events: &mut Vec<Event>) {
        if self.broken.is_some_and(|since| now.saturating_duration_since(since) > RESTART_AFTER) {
            // (An offer that nobody answered does not stand in the way.)
            self.pending = None;
            self.restart(events);
        }
    }

    pub(crate) fn send(&mut self, frame: &Frame) {
        if self.state != Some(LinkState::Connected) {
            return;
        }
        let Some(mid) = self.lines[slot(frame.source)] else { return };
        if let Some(data) = self.cipher.seal(&frame.data, frame.source.is_video()) {
            self.connection.write(mid, frame.source, frame.time, data);
        }
    }

    fn source_of(&self, mid: Mid) -> Option<Source> {
        let ours = self.lines.iter().position(|line| *line == Some(mid)).map(|index| SOURCES[index]);
        ours.or_else(|| self.theirs.iter().find(|(theirs, _)| *theirs == mid).map(|(_, source)| *source))
    }

    pub(crate) fn need_picture(&mut self, source: Source) {
        let theirs = self.theirs.iter().filter(|(_, of)| *of == source).map(|(mid, _)| *mid);
        let mids: Vec<Mid> = theirs.chain(self.lines[slot(source)]).collect();
        for mid in mids {
            self.connection.need_picture(mid);
        }
    }

    pub(crate) fn drain(&mut self, network: &Network, events: &mut Vec<Event>, media: &mut Vec<FromNet>) {
        for report in self.connection.drain(network) {
            match report {
                Report::State(state) => {
                    self.broken = (state == LinkState::Reconnecting).then(Instant::now);
                    if self.state == Some(state) {
                        continue;
                    }
                    if state == LinkState::Connected {
                        media.push(FromNet::NeedPicture(Source::Camera));
                        media.push(FromNet::NeedPicture(Source::Screen));
                    }
                    self.state = Some(state);
                    events.push(Event::Link { link: self.name.clone(), state });
                }
                Report::Bitrate(bitrate) => self.bitrate = bitrate,
                Report::NeedPicture(mid) => media.extend(self.source_of(mid).map(FromNet::NeedPicture)),
                Report::Media(data) => self.on_media(&data, events, media),
            }
        }
    }

    fn on_media(&mut self, data: &MediaData, events: &mut Vec<Event>, media: &mut Vec<FromNet>) {
        let Some(source) = self.source_of(data.mid) else { return };
        if let Some(frame) = frame(data, source, |sealed, video| self.cipher.open(sealed, video)) {
            self.garbled = 0;
            if !data.contiguous && source.is_video() {
                self.connection.need_picture(data.mid);
            }
            media.push(FromNet::Frame { who: self.name.clone(), frame, gap: !data.contiguous });
            return;
        }
        if matches!(self.cipher, Cipher::Waiting) {
            return;
        }
        self.garbled = self.garbled.saturating_add(1);
        // (A few may be from before the keys.)
        if self.garbled == 100 {
            events.push(Event::Undecipherable { link: self.name.clone() });
        }
    }

    pub(crate) fn close(&mut self, network: &Network) {
        self.connection.close(network);
    }
}

fn mids(sdp: &str) -> Vec<Mid> {
    sdp.lines().filter_map(|line| line.strip_prefix("a=mid:")).map(|mid| Mid::from(mid.trim())).collect()
}
