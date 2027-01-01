//! Carries out the orders of the signalling, and moves frames between the
//! codecs and the network.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use str0m::{Candidate, Input};
use tokio::sync::mpsc;
use tokio::time::sleep_until;

use crate::model::{Event, FromNet, Ice, Local, Order, Source, ToNet};
use crate::net::{Network, News};
use crate::peer::{Link, MAX_BITRATE, input};
use crate::seal::{Cipher, Ring};
use crate::server::{self, Server};

/// Frames that wait for the codecs, at most: a second of a large call.
const QUEUE: usize = 1024;

/// The side of the codecs.
#[derive(Debug)]
pub struct Media {
    pub send: mpsc::Sender<ToNet>,
    pub receive: mpsc::Receiver<FromNet>,
}

/// The side of the signalling. The transport ends with it.
#[derive(Debug)]
pub struct Control {
    orders: mpsc::UnboundedSender<Order>,
    events: mpsc::UnboundedReceiver<(u64, Event)>,
    /// The number of the call. What came from earlier ones is too late.
    call: u64,
}

impl Control {
    /// Gives an order. Nothing happens if the transport has ended.
    pub fn order(&mut self, order: Order) {
        if matches!(order, Order::Begin { .. } | Order::End) {
            self.call += 1;
        }
        let _ = self.orders.send(order);
    }

    /// What happens next; `None` if the transport has ended. Can be dropped
    /// at any time.
    pub async fn next(&mut self) -> Option<Event> {
        loop {
            let (call, event) = self.events.recv().await?;
            if call == self.call {
                return Some(event);
            }
        }
    }
}

/// Starts the transport. It needs a runtime, and does nothing before the
/// first order.
#[must_use]
pub fn start() -> (Control, Media) {
    let (orders, take_orders) = mpsc::unbounded_channel();
    let (tell, events) = mpsc::unbounded_channel();
    let (send, take_frames) = mpsc::channel(QUEUE);
    let (give, receive) = mpsc::channel(QUEUE);
    tokio::spawn(run(take_orders, take_frames, tell, give));
    (Control { orders, events, call: 0 }, Media { send, receive })
}

enum Heard {
    Network(News),
    Server(server::Heard),
}

/// A call as the transport sees it.
#[derive(Debug)]
struct Call {
    network: Network,
    /// How others reach us, for links that are still to come.
    ways: Vec<Candidate>,
    links: Vec<Link>,
    /// For links whose offer is slower than their keys.
    ciphers: HashMap<String, Cipher>,
    server: Option<Server>,
    /// The keys for a server, before there is one.
    ring: Ring,
    relay_only: bool,
    encrypted: bool,
    local: Local,
    max: u64,
    bitrate: u64,
    events: Vec<Event>,
    media: Vec<FromNet>,
}

impl Call {
    async fn begin(ice: &Ice, encrypted: bool) -> Self {
        Self {
            network: Network::open(ice).await,
            ways: Vec::new(),
            links: Vec::new(),
            ciphers: HashMap::new(),
            server: None,
            ring: Ring::default(),
            relay_only: ice.relay_only(),
            encrypted,
            local: Local::default(),
            max: ice.max_bitrate_kbps.map_or(MAX_BITRATE, |kbps| u64::from(kbps) * 1000).min(MAX_BITRATE),
            bitrate: 0,
            events: Vec::new(),
            media: Vec::new(),
        }
    }

    fn ring(&mut self) -> &mut Ring {
        self.server.as_mut().map_or(&mut self.ring, |server| &mut server.ring)
    }

    fn link(&mut self, name: &str) -> Option<&mut Link> {
        self.links.iter_mut().find(|link| link.name == name)
    }

    fn connect(&mut self, name: &str, polite: bool) -> &mut Link {
        self.drop_link(name);
        let mut link = Link::new(name, polite, self.max);
        link.set_screen(self.local.screen);
        if let Some(cipher) = self.ciphers.remove(name) {
            link.cipher = cipher;
        }
        for way in &self.ways {
            link.add_way(way.clone(), &mut self.events);
        }
        self.links.push(link);
        let last = self.links.len() - 1;
        &mut self.links[last]
    }

    fn drop_link(&mut self, name: &str) {
        if let Some(index) = self.links.iter().position(|link| link.name == name) {
            self.links.swap_remove(index).close(&self.network);
        }
        self.media.push(FromNet::Gone { who: name.to_owned() });
    }

    fn order(&mut self, order: Order) {
        let mut events = std::mem::take(&mut self.events);
        match order {
            Order::Connect { link, polite } => self.connect(&link, polite).negotiate(&mut events),
            Order::Answer { link, offer } => {
                if self.link(&link).is_none() {
                    self.connect(&link, true);
                }
                if let Some(link) = self.link(&link) {
                    link.signal(&offer, &mut events);
                }
            }
            Order::Signal { link, payload } => {
                if let Some(link) = self.link(&link) {
                    link.signal(&payload, &mut events);
                }
            }
            Order::Keys { link, send, receive } => {
                if let Ok(cipher) = Cipher::direct(&send, &receive) {
                    match self.link(&link) {
                        Some(link) => link.cipher = cipher,
                        None => {
                            self.ciphers.insert(link, cipher);
                        }
                    }
                    self.media.extend([Source::Camera, Source::Screen].map(FromNet::NeedPicture));
                }
            }
            Order::Plain { link } => {
                tracing::debug!("{link} is not encrypted to the end ({})", self.encrypted);
                match self.link(&link) {
                    Some(link) if matches!(link.cipher, Cipher::Waiting) => link.cipher = Cipher::Plain,
                    Some(_) => {}
                    None => {
                        self.ciphers.entry(link).or_insert(Cipher::Plain);
                    }
                }
            }
            Order::Drop { link } => {
                self.ciphers.remove(&link);
                self.drop_link(&link);
            }
            Order::Restart => {
                self.links.iter_mut().for_each(|link| link.restart(&mut events));
                self.server.iter_mut().for_each(Server::restart);
            }
            Order::OurKey { key, index } => {
                if self.ring().set_ours(&key, index).is_err() {
                    tracing::warn!("a key for the media server is not usable");
                }
            }
            Order::TheirKey { who, key, index } => {
                if self.ring().set(&who, &key, index).is_err() {
                    tracing::warn!("the key of {who} is not usable");
                }
                self.media.extend([Source::Camera, Source::Screen].map(FromNet::NeedPicture));
            }
            Order::Server { url, token } => {
                let ring = match self.server.take() {
                    Some(server) => server.close(),
                    None => std::mem::take(&mut self.ring),
                };
                self.server = Some(Server::new(url, token, self.encrypted, self.relay_only, self.max, ring));
            }
            Order::Send(local) => {
                self.local = local;
                for link in &mut self.links {
                    link.set_screen(local.screen);
                    link.negotiate(&mut events);
                }
            }
            Order::Begin { .. } | Order::End => {}
        }
        self.events = events;
    }

    /// Whether this may leave the device right now.
    const fn may_send(&self, source: Source) -> bool {
        match source {
            Source::Microphone => self.local.audio && !self.local.muted,
            Source::Camera => self.local.video,
            Source::Screen | Source::ScreenAudio => self.local.screen,
        }
    }

    fn encoded(&mut self, media: ToNet) {
        match media {
            ToNet::Frame(frame) if self.may_send(frame.source) => {
                self.links.iter_mut().for_each(|link| link.send(&frame));
                self.server.iter_mut().for_each(|server| server.send(&frame));
            }
            ToNet::Frame(_) => {}
            ToNet::NeedPicture { who, source } => {
                if let Some(link) = self.link(&who) {
                    link.need_picture(source);
                }
                if let Some(server) = &mut self.server {
                    server.need_picture(&who, source);
                }
            }
        }
    }

    /// Waits for the network or the media server. Can be dropped at any time.
    async fn next(&mut self) -> Heard {
        let server = async {
            match &mut self.server {
                Some(server) => server.next().await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            news = self.network.next() => Heard::Network(news),
            heard = server => Heard::Server(heard),
        }
    }

    async fn news(&mut self, heard: Heard) {
        let news = match heard {
            Heard::Network(news) => news,
            Heard::Server(heard) => {
                if let Some(server) = &mut self.server {
                    server.take(heard).await;
                }
                return;
            }
        };
        match news {
            News::Way(way) => {
                for link in &mut self.links {
                    link.add_way(way.clone(), &mut self.events);
                }
                self.ways.push(way);
            }
            News::Packet { to, from, data } => {
                let Some(input) = input(from, to, &data) else { return };
                if let Some(link) = self.links.iter_mut().find(|link| link.accepts(&input)) {
                    link.input(input);
                }
            }
        }
    }

    /// Everything that follows from what just happened.
    fn settle(&mut self) {
        let now = Instant::now();
        for link in &mut self.links {
            if link.wake() <= now {
                link.input(Input::Timeout(now));
            }
            link.tick(now, &mut self.events);
            link.drain(&self.network, &mut self.events, &mut self.media);
        }
        if let Some(server) = &mut self.server {
            server.settle(self.local, &mut self.events, &mut self.media);
        }
        // One encoder is for everybody, so the slowest link counts.
        let links = self.links.iter().map(|link| link.bitrate);
        let all = links.chain(self.server.as_ref().map(|server| server.bitrate));
        let bitrate = all.min().unwrap_or(0).min(self.max);
        if bitrate.abs_diff(self.bitrate) * 20 > self.bitrate {
            self.bitrate = bitrate;
            self.media.push(FromNet::Bitrate(bitrate));
        }
    }

    fn wake(&self) -> Instant {
        // (Broken links are looked after once in a while.)
        let later = Instant::now() + Duration::from_millis(500);
        let server = self.server.as_ref().and_then(Server::wake);
        self.links.iter().map(Link::wake).chain(server).fold(later, Instant::min)
    }
}

async fn run(
    mut orders: mpsc::UnboundedReceiver<Order>,
    mut frames: mpsc::Receiver<ToNet>,
    tell: mpsc::UnboundedSender<(u64, Event)>,
    give: mpsc::Sender<FromNet>,
) {
    let mut call: Option<Call> = None;
    let mut number = 0;
    loop {
        let wake = call.as_ref().map(Call::wake);
        tokio::select! {
            order = orders.recv() => match order {
                Some(Order::Begin { ice, encrypted }) => {
                    number += 1;
                    end(&mut call, &give);
                    // (Frames of an earlier call are not for this one.)
                    while frames.try_recv().is_ok() {}
                    call = Some(Call::begin(&ice, encrypted).await);
                }
                Some(Order::End) => {
                    number += 1;
                    end(&mut call, &give);
                }
                Some(order) => {
                    if let Some(call) = &mut call {
                        call.order(order);
                    }
                }
                None => return end(&mut call, &give),
            },
            Some(media) = frames.recv() => {
                if let Some(call) = &mut call {
                    call.encoded(media);
                }
            }
            news = async { match &mut call {
                Some(call) => call.next().await,
                None => std::future::pending().await,
            } } => {
                if let Some(call) = &mut call {
                    call.news(news).await;
                }
            }
            () = async { match wake {
                Some(wake) => sleep_until(wake.into()).await,
                None => std::future::pending().await,
            } } => {}
        }
        let Some(call) = &mut call else { continue };
        call.settle();
        for event in call.events.drain(..) {
            let _ = tell.send((number, event));
        }
        for media in call.media.drain(..) {
            // Who does not keep up loses something; the rest stays in time.
            let _ = give.try_send(media);
        }
    }
}

fn end(call: &mut Option<Call>, give: &mpsc::Sender<FromNet>) {
    if let Some(mut call) = call.take() {
        for link in &mut call.links {
            link.close(&call.network);
        }
        if let Some(server) = call.server.take() {
            server.close();
        }
        let _ = give.try_send(FromNet::End);
    }
}

#[cfg(test)]
mod tests {
    use tokio::time::timeout;

    use super::*;
    use crate::keys::new_media_key;
    use crate::model::{Frame, LinkState, SignalKind};

    struct Side {
        control: Control,
        media: Media,
    }

    impl Side {
        fn new() -> Self {
            let (control, media) = start();
            Self { control, media }
        }

        fn order(&mut self, order: Order) {
            self.control.order(order);
        }

        fn begin(&mut self, local: Local) {
            self.order(Order::Begin { ice: Ice::default(), encrypted: true });
            self.order(Order::Send(local));
        }
    }

    /// Passes signals on until both are connected.
    async fn introduce(a: &mut Side, b: &mut Side, mut others: u8) {
        let mut answered = false;
        while others > 0 {
            let (event, from_a) = tokio::select! {
                Some(event) = a.control.next() => (event, true),
                Some(event) = b.control.next() => (event, false),
            };
            match event {
                Event::Signal { kind: SignalKind::Offer, payload, .. } if from_a && !answered => {
                    answered = true;
                    b.order(Order::Answer { link: "a".into(), offer: payload });
                }
                Event::Signal { payload, .. } if from_a => {
                    b.order(Order::Signal { link: "a".into(), payload });
                }
                Event::Signal { payload, .. } => a.order(Order::Signal { link: "b".into(), payload }),
                Event::Link { state: LinkState::Connected, .. } => others -= 1,
                other => panic!("{other:?}"),
            }
        }
    }

    async fn frame(media: &mut mpsc::Receiver<FromNet>, source: Source) -> Frame {
        loop {
            if let FromNet::Frame { frame, .. } = media.recv().await.unwrap()
                && frame.source == source
            {
                return frame;
            }
        }
    }

    fn vp8(size: usize) -> Vec<u8> {
        let mut data = vec![0x10, 0, 0, 0x9d, 0x01, 0x2a, 64, 0, 64, 0];
        data.resize(size, 7);
        data
    }

    #[tokio::test]
    async fn sound_and_pictures_get_through() {
        let (mut a, mut b) = (Side::new(), Side::new());
        let all = Local { audio: true, video: true, screen: false, ..Local::default() };
        a.begin(all);
        b.begin(Local { audio: false, ..all });
        let (one, two) = (new_media_key().unwrap(), new_media_key().unwrap());
        a.order(Order::Connect { link: "b".into(), polite: false });
        a.order(Order::Keys { link: "b".into(), send: one.clone(), receive: two.clone() });
        timeout(Duration::from_secs(10), introduce(&mut a, &mut b, 2)).await.unwrap();
        b.order(Order::Keys { link: "a".into(), send: two, receive: one });

        let (to_b, to_a) = (a.media.send.clone(), b.media.send.clone());
        let talk = tokio::spawn(async move {
            for index in 0..10_000_u64 {
                let sound = |text: &[u8]| {
                    ToNet::Frame(Frame { source: Source::Microphone, data: text.to_vec(), time: index * 960 })
                };
                let picture = |source| ToNet::Frame(Frame { source, data: vp8(5000), time: index * 1800 });
                to_b.send(sound(b"\xfcfrom a")).await.unwrap();
                // (Bob's microphone is off. This must never arrive.)
                to_a.send(sound(b"\xfcfrom b")).await.unwrap();
                if index % 5 == 0 {
                    to_b.send(picture(Source::Screen)).await.unwrap();
                    to_a.send(picture(Source::Camera)).await.unwrap();
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        });
        let wait = Duration::from_secs(10);
        let sound = timeout(wait, frame(&mut b.media.receive, Source::Microphone)).await.unwrap();
        assert_eq!(sound.data, b"\xfcfrom a");
        assert_eq!(timeout(wait, frame(&mut a.media.receive, Source::Camera)).await.unwrap().data, vp8(5000));

        // A screen needs another offer, here from the one who was called.
        a.order(Order::Send(Local { screen: true, ..all }));
        let pass = async {
            loop {
                tokio::select! {
                    Some(Event::Signal { payload, .. }) = a.control.next() => {
                        b.order(Order::Signal { link: "a".into(), payload });
                    }
                    Some(Event::Signal { payload, .. }) = b.control.next() => {
                        a.order(Order::Signal { link: "b".into(), payload });
                    }
                    frame = frame(&mut b.media.receive, Source::Screen) => return frame,
                }
            }
        };
        assert_eq!(timeout(wait, pass).await.unwrap().data.len(), 5000);
        while let Ok(media) = a.media.receive.try_recv() {
            assert!(!matches!(media, FromNet::Frame { frame: Frame { source: Source::Microphone, .. }, .. }));
        }
        talk.abort();
        a.order(Order::End);
        let over = async { while a.media.receive.recv().await != Some(FromNet::End) {} };
        timeout(wait, over).await.unwrap();
    }
}
