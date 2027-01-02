//! Sound and pictures of the call: joins microphone, loudspeakers, camera and
//! screen with the transport.
//!
//! It has a thread of its own, so that nothing else can hold up the sound.

use std::collections::{BTreeMap, BTreeSet};

use ferrix_audio::{Gate, Heard, Ringing, Spoken, Talk, Tone};
use ferrix_core::calls::{Frame, FromNet, Media, Source, ToNet};
use ferrix_video::{Picture, Taken, Taking, Watch, Watched};
use tokio::sync::mpsc;

/// Gives a picture to the interface, or takes it away. The name says what it
/// shows: `<sid>/camera`, and `me` for this person.
pub(crate) type Show = Box<dyn Fn(String, Option<Picture>) + Send + Sync>;

/// How this person is called among those who speak.
pub(crate) const ME: &str = "me";

/// Until the transport knows better, in bits a second.
const FIRST: u64 = 600_000;
/// More is of no use for one picture.
const BEST_CAMERA: u32 = 2_500;
const BEST_SCREEN: u32 = 4_000;

/// The devices by their names; empty for those of the system.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Devices {
    pub(crate) microphone: String,
    pub(crate) speaker: String,
    pub(crate) camera: String,
}

/// What should be on right now.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Scene {
    /// Something is heard, and maybe said.
    pub(crate) on: bool,
    /// Others get it. Otherwise it is only for a look before the call.
    pub(crate) live: bool,
    pub(crate) microphone: bool,
    /// When it sends.
    pub(crate) gate: Gate,
    /// How loud everybody is, and somebody: 1 is as they are.
    pub(crate) volume: f32,
    pub(crate) volumes: BTreeMap<String, f32>,
    pub(crate) camera: bool,
    /// What is shown of the screen.
    pub(crate) screen: Option<String>,
    /// Together with what the computer plays.
    pub(crate) sound: bool,
    pub(crate) ringing: Option<Ringing>,
    pub(crate) devices: Devices,
    /// Whose pictures there are.
    pub(crate) pictures: BTreeSet<(String, bool)>,
    /// Whose shared sound is not wanted.
    pub(crate) hushed: BTreeSet<String>,
}

/// What the presenter has to know.
#[derive(Debug)]
pub(crate) enum Event {
    Speaking(BTreeSet<String>),
    Level(f32),
    /// A device does not work: `sound`, `camera` or `screen`.
    Trouble {
        device: &'static str,
        why: String,
    },
}

enum Inner {
    Heard(Heard),
    Taken(Source, u64, Taken),
    Watched(String, Source, Watched),
}

/// The studio. It closes with this value.
#[derive(Debug)]
pub(crate) struct Studio {
    scenes: mpsc::UnboundedSender<Scene>,
    last: Scene,
}

impl Studio {
    pub(crate) fn start(media: Media, show: Show, tell: mpsc::UnboundedSender<Event>) -> Self {
        let (scenes, receiver) = mpsc::unbounded_channel();
        let run = move || match tokio::runtime::Builder::new_current_thread().build() {
            Ok(runtime) => runtime.block_on(run(media, show, tell, receiver)),
            Err(error) => tracing::error!("there will be no calls: {error}"),
        };
        if let Err(error) = std::thread::Builder::new().name("ferrix-studio".into()).spawn(run) {
            tracing::error!("there will be no calls: {error}");
        }
        Self { scenes, last: Scene::default() }
    }

    pub(crate) fn set(&mut self, scene: Scene) {
        if self.last != scene {
            self.last = scene.clone();
            let _ = self.scenes.send(scene);
        }
    }
}

struct Room {
    scene: Scene,
    send: mpsc::Sender<ToNet>,
    show: Show,
    tell: mpsc::UnboundedSender<Event>,
    inner: mpsc::UnboundedSender<Inner>,
    talk: Option<Talk>,
    tone: Option<(Ringing, Tone)>,
    camera: Option<Taking>,
    screen: Option<Taking>,
    /// Counts cameras and screens: what an earlier one still says is ignored.
    number: u64,
    numbers: [u64; 2],
    watches: BTreeMap<(String, Source), Watch>,
    bitrate: u64,
}

async fn run(
    media: Media,
    show: Show,
    tell: mpsc::UnboundedSender<Event>,
    mut scenes: mpsc::UnboundedReceiver<Scene>,
) {
    let (inner, mut events) = mpsc::unbounded_channel();
    let Media { send, mut receive } = media;
    let mut room = Room {
        scene: Scene::default(),
        send,
        show,
        tell,
        inner,
        talk: None,
        tone: None,
        camera: None,
        screen: None,
        number: 0,
        numbers: [0; 2],
        watches: BTreeMap::new(),
        bitrate: FIRST,
    };
    loop {
        tokio::select! {
            scene = scenes.recv() => match scene {
                Some(scene) => room.change(scene),
                None => return,
            },
            Some(event) = events.recv() => room.inner(event),
            frame = receive.recv() => match frame {
                Some(frame) => room.receive(frame),
                None => return,
            },
        }
    }
}

const fn place(source: Source) -> usize {
    if matches!(source, Source::Screen) { 1 } else { 0 }
}

fn name(who: &str, source: Source) -> String {
    format!("{who}/{}", if source == Source::Screen { "screen" } else { "camera" })
}

/// The shared sound of somebody has a flow of its own.
fn voice(who: &str, source: Source) -> String {
    if source == Source::ScreenAudio { format!("{who} screen") } else { who.to_owned() }
}

impl Room {
    fn change(&mut self, scene: Scene) {
        let old = std::mem::replace(&mut self.scene, scene);
        let scene = self.scene.clone();
        if self.tone.as_ref().map(|(what, _)| *what) != scene.ringing {
            self.tone = scene.ringing.map(|what| (what, Tone::start(what, scene.devices.speaker.clone())));
        }
        if !scene.on {
            self.talk = None;
        } else if let Some(talk) = &self.talk {
            if old.devices != scene.devices {
                talk.devices(scene.devices.microphone.clone(), scene.devices.speaker.clone());
            }
        } else {
            let inner = self.inner.clone();
            let (microphone, speaker) = (scene.devices.microphone.clone(), scene.devices.speaker.clone());
            self.talk = Some(Talk::start(ME, microphone, speaker, move |event| {
                let _ = inner.send(Inner::Heard(event));
            }));
        }
        if let Some(talk) = &self.talk {
            talk.gate(scene.gate);
            talk.microphone(scene.microphone);
            talk.volume(None, scene.volume);
            for (who, volume) in &scene.volumes {
                for source in [Source::Microphone, Source::ScreenAudio] {
                    talk.volume(Some(voice(who, source)), *volume);
                }
            }
            talk.computer(scene.live && scene.sound && scene.screen.is_some());
        }
        if !scene.camera || old.devices.camera != scene.devices.camera {
            self.stop(Source::Camera);
        }
        if scene.camera && self.camera.is_none() {
            let tell = self.taker(Source::Camera);
            self.camera = Some(Taking::camera(scene.devices.camera.clone(), tell));
        }
        if old.screen != scene.screen {
            self.stop(Source::Screen);
        }
        if let (Some(id), None) = (&scene.screen, &self.screen) {
            let tell = self.taker(Source::Screen);
            self.screen = Some(Taking::screen(id.clone(), tell));
        }
        if !scene.live {
            self.bitrate = FIRST;
        }
        self.share();
        // Whoever turned off the camera must not stay on the screen.
        for (who, screen) in old.pictures.difference(&scene.pictures) {
            let source = if *screen { Source::Screen } else { Source::Camera };
            self.watches.remove(&(who.clone(), source));
            (self.show)(name(who, source), None);
            if let (true, Some(talk)) = (*screen, &self.talk) {
                talk.gone(voice(who, Source::ScreenAudio));
            }
        }
    }

    fn taker(&mut self, source: Source) -> impl Fn(Taken) + Send + 'static {
        self.number += 1;
        let number = self.number;
        self.numbers[place(source)] = number;
        let inner = self.inner.clone();
        move |taken| {
            let _ = inner.send(Inner::Taken(source, number, taken));
        }
    }

    fn stop(&mut self, source: Source) {
        let taking = if source == Source::Screen { &mut self.screen } else { &mut self.camera };
        if taking.take().is_some() {
            self.numbers[place(source)] = 0;
            (self.show)(name(ME, source), None);
        }
    }

    /// Divides what fits through among camera and screen.
    fn share(&self) {
        let all =
            if self.scene.live { u32::try_from(self.bitrate / 1000).unwrap_or(u32::MAX).max(50) } else { 0 };
        let screen = if self.camera.is_some() { all / 4 * 3 } else { all };
        let camera = if self.screen.is_some() { all / 4 } else { all };
        if let Some(taking) = &self.camera {
            taking.rate(camera.min(BEST_CAMERA));
        }
        if let Some(taking) = &self.screen {
            taking.rate(screen.min(BEST_SCREEN));
        }
    }

    fn inner(&mut self, event: Inner) {
        match event {
            Inner::Heard(Heard::Spoken(spoken)) => {
                let (source, data, time) = match spoken {
                    Spoken::Microphone { packet, time } => (Source::Microphone, packet, time),
                    Spoken::Computer { packet, time } => (Source::ScreenAudio, packet, time),
                };
                self.transmit(Frame { source, data, time });
            }
            Inner::Heard(Heard::Speaking(mut who)) => {
                who.retain(|who| !who.contains(' '));
                let _ = self.tell.send(Event::Speaking(who));
            }
            Inner::Heard(Heard::Level(level)) => {
                // (Whoever sets how loud it must be wants to see it.)
                if !self.scene.live || matches!(self.scene.gate, Gate::Voice(_)) {
                    let _ = self.tell.send(Event::Level(level));
                }
            }
            Inner::Heard(Heard::Trouble(error)) => self.trouble("sound", &error.to_string()),
            Inner::Taken(source, number, _) if self.numbers[place(source)] != number => {}
            Inner::Taken(source, _, Taken::Picture(picture)) => (self.show)(name(ME, source), Some(picture)),
            Inner::Taken(source, _, Taken::Encoded { data, time }) => {
                // Without this one the next ones cannot be read.
                if !self.transmit(Frame { source, data, time }) {
                    self.whole(source);
                }
            }
            Inner::Taken(source, _, Taken::Trouble(error)) => {
                self.stop(source);
                self.trouble(if source == Source::Screen { "screen" } else { "camera" }, &error.to_string());
            }
            Inner::Watched(who, source, watched) => {
                if !self.watches.contains_key(&(who.clone(), source)) {
                    return;
                }
                match watched {
                    Watched::Picture(picture) => (self.show)(name(&who, source), Some(picture)),
                    Watched::NeedWhole => {
                        let _ = self.send.try_send(ToNet::NeedPicture { who, source });
                    }
                }
            }
        }
    }

    fn trouble(&self, device: &'static str, why: &str) {
        let _ = self.tell.send(Event::Trouble { device, why: why.to_owned() });
    }

    /// Returns whether there was room for it.
    fn transmit(&self, frame: Frame) -> bool {
        !self.scene.live || self.send.try_send(ToNet::Frame(frame)).is_ok()
    }

    fn whole(&self, source: Source) {
        let taking = if source == Source::Screen { &self.screen } else { &self.camera };
        if let Some(taking) = taking {
            taking.whole();
        }
    }

    fn receive(&mut self, event: FromNet) {
        match event {
            FromNet::Frame { who, frame, gap } if frame.source.is_video() => {
                let source = frame.source;
                if !self.scene.pictures.contains(&(who.clone(), source == Source::Screen)) {
                    return;
                }
                let inner = self.inner.clone();
                let watch = self.watches.entry((who.clone(), source)).or_insert_with(|| {
                    Watch::start(move |watched| {
                        let _ = inner.send(Inner::Watched(who.clone(), source, watched));
                    })
                });
                watch.frame(frame.data, gap);
            }
            FromNet::Frame { who, frame, .. }
                if frame.source == Source::ScreenAudio && self.scene.hushed.contains(&who) => {}
            FromNet::Frame { who, frame, .. } => {
                if let Some(talk) = &self.talk {
                    talk.hear(voice(&who, frame.source), frame.data, frame.time);
                }
            }
            FromNet::NeedPicture(source) => self.whole(source),
            FromNet::Bitrate(bitrate) => {
                self.bitrate = bitrate;
                self.share();
            }
            FromNet::Gone { who } => {
                if let Some(talk) = &self.talk {
                    talk.gone(voice(&who, Source::ScreenAudio));
                    talk.gone(who.clone());
                }
                for source in [Source::Camera, Source::Screen] {
                    if self.watches.remove(&(who.clone(), source)).is_some() {
                        (self.show)(name(&who, source), None);
                    }
                }
            }
            FromNet::End => {
                for (who, source) in std::mem::take(&mut self.watches).into_keys() {
                    (self.show)(name(&who, source), None);
                }
                self.bitrate = FIRST;
            }
        }
    }
}
