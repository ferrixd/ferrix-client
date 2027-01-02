//! The sound of a call: speaks and hears at the same time.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

use opus::{Application, Bitrate, Channels, Encoder};
use sonora::config::{AdaptiveDigital, EchoCanceller, GainController2, HighPassFilter, NoiseSuppression};
use sonora::{AudioProcessing, Config, StreamConfig};

use crate::device::{From, Input, Output};
use crate::jitter::Voice;
use crate::{AudioError, RATE, Resampler};

/// 10 milliseconds, the step of the echo canceller, and the two of a packet.
const STEP: usize = 480;
const FRAME: usize = 960;

const TICK: Duration = Duration::from_millis(5);
/// How much the loudspeakers get ahead.
const LEAD: Duration = Duration::from_millis(40);
/// A device that does not work is tried again after this.
const AGAIN: Duration = Duration::from_secs(2);
/// Louder than this is speech, for a while longer than it lasts.
const SPEECH: f32 = 0.012;
const HOLD: Duration = Duration::from_millis(400);
/// The end of a word is still sent when the key is up or the voice is low, and
/// so are this many packets from before the voice was loud enough.
const TAIL: Duration = Duration::from_millis(500);
const AFTER_KEY: Duration = Duration::from_millis(150);
const BEFORE: usize = 5;
/// From loudness to what people see.
const SCALE: f32 = 5.0;

/// What this device sends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Spoken {
    Microphone {
        packet: Vec<u8>,
        time: u64,
    },
    /// What the computer plays, without the call itself.
    Computer {
        packet: Vec<u8>,
        time: u64,
    },
}

/// What happens.
#[derive(Debug)]
pub enum Heard {
    Spoken(Spoken),
    /// Who speaks right now, each time that changes.
    Speaking(BTreeSet<String>),
    /// How loud this person is, from 0 to 1, some times a second.
    Level(f32),
    /// The loudspeakers or the microphone do not work. They are tried again.
    Trouble(AudioError),
}

/// When what the microphone hears is sent, while it is on.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum Gate {
    #[default]
    Open,
    /// Only what is as loud as this, on the scale of [`Heard::Level`].
    Voice(f32),
    /// Nothing, until somebody holds the key to talk.
    Closed,
}

/// Lets through what is to be sent.
#[derive(Debug, Default)]
struct Door {
    gate: Gate,
    until: Option<Instant>,
    /// What was heard just before it opens.
    before: VecDeque<(Vec<u8>, u64)>,
}

impl Door {
    fn set(&mut self, gate: Gate, now: Instant) {
        if gate == self.gate {
            return;
        }
        self.until = (self.gate == Gate::Open).then(|| now + AFTER_KEY);
        self.gate = gate;
        self.before.clear();
    }

    /// Whether what is this loud may go out now.
    fn is_open(&mut self, level: f32, now: Instant) -> bool {
        if matches!(self.gate, Gate::Voice(least) if level >= least) {
            self.until = Some(now + TAIL);
        }
        self.gate == Gate::Open || self.until.is_some_and(|until| now <= until)
    }

    /// What goes out with this packet.
    fn pass(&mut self, packet: Vec<u8>, time: u64, level: f32, now: Instant) -> Vec<(Vec<u8>, u64)> {
        self.before.push_back((packet, time));
        if self.is_open(level, now) {
            return self.before.drain(..).collect();
        }
        let keep = if matches!(self.gate, Gate::Voice(_)) { BEFORE } else { 0 };
        while self.before.len() > keep {
            self.before.pop_front();
        }
        Vec::new()
    }
}

#[derive(Debug)]
enum Command {
    Hear { who: String, packet: Vec<u8>, time: u64 },
    Gone(String),
    Microphone(bool),
    Gate(Gate),
    Volume { who: Option<String>, volume: f32 },
    Computer(bool),
    Devices { microphone: String, speaker: String },
}

/// The sound of one call. It ends with this value.
#[derive(Debug)]
pub struct Talk(Sender<Command>);

impl Talk {
    /// Opens the loudspeakers, by name or those of the system. The
    /// microphone stays off at first. Whoever speaks as `me` is this person.
    pub fn start(
        me: &str,
        microphone: String,
        speaker: String,
        tell: impl Fn(Heard) + Send + 'static,
    ) -> Self {
        let (sender, commands) = channel();
        let me = me.to_owned();
        let run = move || Runner::new(me, microphone, speaker, tell).run(&commands);
        if let Err(error) = thread::Builder::new().name("ferrix-talk".into()).spawn(run) {
            tracing::error!("no thread for the sound: {error}");
        }
        Self(sender)
    }

    /// An Opus packet of somebody, with its time in 1/48000 s.
    pub fn hear(&self, who: String, packet: Vec<u8>, time: u64) {
        self.send(Command::Hear { who, packet, time });
    }

    /// Nothing more comes from them.
    pub fn gone(&self, who: String) {
        self.send(Command::Gone(who));
    }

    pub fn microphone(&self, on: bool) {
        self.send(Command::Microphone(on));
    }

    /// When to send what the microphone hears.
    pub fn gate(&self, gate: Gate) {
        self.send(Command::Gate(gate));
    }

    /// How loud somebody is, or everybody: 1 is as they are.
    pub fn volume(&self, who: Option<String>, volume: f32) {
        self.send(Command::Volume { who, volume });
    }

    /// Whether to send what the computer plays.
    pub fn computer(&self, on: bool) {
        self.send(Command::Computer(on));
    }

    pub fn devices(&self, microphone: String, speaker: String) {
        self.send(Command::Devices { microphone, speaker });
    }

    fn send(&self, command: Command) {
        let _ = self.0.send(command);
    }
}

/// Something that is recorded, cleaned and encoded.
struct Recorder {
    input: Input,
    channels: usize,
    rest: Vec<f32>,
    /// What does not fill a packet yet.
    clean: Vec<f32>,
    echo: AudioProcessing,
    encoder: Encoder,
}

impl Recorder {
    fn microphone(name: &str) -> Result<Self, AudioError> {
        let mut encoder = Encoder::new(RATE, Channels::Mono, Application::Voip)?;
        encoder.set_bitrate(Bitrate::Bits(40_000))?;
        // Copies for packets that get lost, and no packets for silence.
        encoder.set_inband_fec(true)?;
        encoder.set_packet_loss_perc(5)?;
        encoder.set_dtx(true)?;
        let config = Config {
            high_pass_filter: Some(HighPassFilter::default()),
            echo_canceller: Some(EchoCanceller::default()),
            noise_suppression: Some(NoiseSuppression::default()),
            gain_controller2: Some(GainController2 {
                adaptive_digital: Some(AdaptiveDigital::default()),
                ..GainController2::default()
            }),
            ..Config::default()
        };
        Self::new(Input::open(From::Microphone(name), false)?, 1, config, encoder)
    }

    /// What a loudspeaker plays. Everybody else is taken out of it, as they
    /// would hear themselves.
    fn computer(speaker: &str) -> Result<Self, AudioError> {
        let mut encoder = Encoder::new(RATE, Channels::Stereo, Application::Audio)?;
        encoder.set_bitrate(Bitrate::Bits(96_000))?;
        let mut config = Config { echo_canceller: Some(EchoCanceller::default()), ..Config::default() };
        config.pipeline.multi_channel_capture = true;
        config.pipeline.multi_channel_render = true;
        Self::new(Input::open(From::Speaker(speaker), true)?, 2, config, encoder)
    }

    fn new(input: Input, channels: u16, config: Config, encoder: Encoder) -> Result<Self, AudioError> {
        let mut echo = AudioProcessing::builder()
            .config(config)
            .capture_config(StreamConfig::new(RATE, channels))
            .render_config(StreamConfig::new(RATE, 2))
            .build();
        let _ = echo.set_stream_delay_ms(60);
        let channels = usize::from(channels);
        Ok(Self { input, channels, rest: Vec::new(), clean: Vec::new(), echo, encoder })
    }

    /// Learns what the loudspeakers play.
    fn playing(&mut self, left: &[f32], right: &[f32]) {
        let (mut a, mut b) = ([0.0; STEP], [0.0; STEP]);
        let _ = self.echo.process_render_f32(&[left, right], &mut [&mut a, &mut b]);
    }

    /// Cleans what was recorded. Returns packets with their number of samples
    /// and how loud they are.
    fn read(&mut self) -> Vec<(Result<Vec<u8>, AudioError>, f32)> {
        self.rest.extend_from_slice(self.input.read());
        let step = STEP * self.channels;
        let full = self.rest.len() / step * step;
        for part in self.rest.drain(..full).collect::<Vec<_>>().chunks(step) {
            let split = |channel: usize| {
                part.iter().skip(channel).step_by(self.channels).copied().collect::<Vec<f32>>()
            };
            let input: Vec<Vec<f32>> = (0..self.channels).map(split).collect();
            let mut clean = input.clone();
            {
                let input: Vec<&[f32]> = input.iter().map(Vec::as_slice).collect();
                let mut clean: Vec<&mut [f32]> = clean.iter_mut().map(Vec::as_mut_slice).collect();
                let _ = self.echo.process_capture_f32(&input, &mut clean);
            }
            for sample in 0..STEP {
                self.clean.extend(clean.iter().map(|channel| channel[sample]));
            }
        }
        let frame = FRAME * self.channels;
        let full = self.clean.len() / frame * frame;
        let frames: Vec<f32> = self.clean.drain(..full).collect();
        let encode = |frame: &[f32]| {
            (self.encoder.encode_vec_float(frame, 1275).map_err(AudioError::from), loudness(frame))
        };
        frames.chunks(frame).map(encode).collect()
    }
}

fn loudness(samples: &[f32]) -> f32 {
    (samples.iter().map(|sample| sample * sample).sum::<f32>() / samples.len().max(1) as f32).sqrt()
}

struct Runner<F> {
    me: String,
    tell: F,
    names: (String, String),
    /// The microphone was wanted once. It stays open while it is muted, so
    /// that headphones do not switch back and forth.
    wanted: bool,
    muted: bool,
    door: Door,
    volume: f32,
    volumes: BTreeMap<String, f32>,
    computer: bool,
    microphone: Option<Recorder>,
    speaker: Option<(Output, Resampler)>,
    playing: Option<Recorder>,
    /// When to try a device again: loudspeakers, microphone and computer.
    again: [Option<Instant>; 3],
    voices: BTreeMap<String, Voice>,
    spoke: BTreeMap<String, Instant>,
    speaking: BTreeSet<String>,
    /// The time of the next packets of the microphone and the computer.
    times: [u64; 2],
    frames: u32,
    /// What was played when nothing could be.
    idle: Instant,
}

impl<F: Fn(Heard)> Runner<F> {
    fn new(me: String, microphone: String, speaker: String, tell: F) -> Self {
        Self {
            me,
            tell,
            names: (microphone, speaker),
            wanted: false,
            muted: true,
            door: Door::default(),
            volume: 1.0,
            volumes: BTreeMap::new(),
            computer: false,
            microphone: None,
            speaker: None,
            playing: None,
            again: [None; 3],
            voices: BTreeMap::new(),
            spoke: BTreeMap::new(),
            speaking: BTreeSet::new(),
            times: [0; 2],
            frames: 0,
            idle: Instant::now(),
        }
    }

    fn run(mut self, commands: &Receiver<Command>) {
        loop {
            self.open();
            self.play();
            self.record();
            self.look_who_speaks();
            let mut next = commands.recv_timeout(TICK);
            loop {
                match next {
                    Ok(command) => self.command(command),
                    Err(RecvTimeoutError::Timeout) => break,
                    Err(RecvTimeoutError::Disconnected) => return,
                }
                next = commands.try_recv().map_err(|error| match error {
                    std::sync::mpsc::TryRecvError::Empty => RecvTimeoutError::Timeout,
                    std::sync::mpsc::TryRecvError::Disconnected => RecvTimeoutError::Disconnected,
                });
            }
        }
    }

    fn command(&mut self, command: Command) {
        match command {
            Command::Hear { who, packet, time } => {
                let now = Instant::now();
                if !self.voices.contains_key(&who) {
                    match Voice::new(now) {
                        Ok(voice) => {
                            self.voices.insert(who.clone(), voice);
                        }
                        Err(error) => tracing::error!("no decoder: {error}"),
                    }
                }
                if let Some(voice) = self.voices.get_mut(&who) {
                    voice.push(time, packet, now);
                }
            }
            Command::Gone(who) => {
                self.voices.remove(&who);
                self.spoke.remove(&who);
            }
            Command::Microphone(on) => {
                self.wanted |= on;
                self.muted = !on;
            }
            Command::Gate(gate) => self.door.set(gate, Instant::now()),
            Command::Volume { who: Some(who), volume } => {
                self.volumes.insert(who, volume);
            }
            Command::Volume { who: None, volume } => self.volume = volume,
            Command::Computer(on) => {
                self.computer = on;
                if !on {
                    self.playing = None;
                }
            }
            Command::Devices { microphone, speaker } => {
                if self.names.0 != microphone {
                    self.microphone = None;
                }
                if self.names.1 != speaker {
                    self.speaker = None;
                    self.playing = None;
                }
                self.names = (microphone, speaker);
                self.again = [None; 3];
            }
        }
    }

    /// Opens the devices that are wanted and not there.
    fn open(&mut self) {
        let now = Instant::now();
        let due = |again: Option<Instant>| again.is_none_or(|at| at <= now);
        if self.speaker.as_ref().is_some_and(|(output, _)| output.failed()) {
            self.speaker = None;
        }
        if self.microphone.as_ref().is_some_and(|it| it.input.failed()) {
            self.microphone = None;
        }
        if self.playing.as_ref().is_some_and(|it| it.input.failed()) {
            self.playing = None;
        }
        if self.speaker.is_none() && due(self.again[0]) {
            match Output::open(&self.names.1) {
                Ok(output) => {
                    let resampler = Resampler::new(RATE, output.rate(), 2);
                    self.speaker = Some((output, resampler));
                    self.again[0] = None;
                }
                Err(error) => self.trouble(0, error),
            }
        }
        if self.wanted && self.microphone.is_none() && due(self.again[1]) {
            match Recorder::microphone(&self.names.0) {
                Ok(recorder) => {
                    self.microphone = Some(recorder);
                    self.again[1] = None;
                }
                Err(error) => self.trouble(1, error),
            }
        }
        if self.computer && self.playing.is_none() && due(self.again[2]) {
            match Recorder::computer(&self.names.1) {
                Ok(recorder) => {
                    self.playing = Some(recorder);
                    self.again[2] = None;
                }
                Err(error) => self.trouble(2, error),
            }
        }
    }

    fn trouble(&mut self, device: usize, error: AudioError) {
        // (Said once.)
        if self.again[device].is_none() {
            (self.tell)(Heard::Trouble(error));
        }
        self.again[device] = Some(Instant::now() + AGAIN);
    }

    fn play(&mut self) {
        loop {
            let now = Instant::now();
            match &self.speaker {
                Some((output, _)) if output.lead() < LEAD => self.idle = now,
                Some(_) => return,
                // Time goes on without loudspeakers, too.
                None if now.saturating_duration_since(self.idle) >= Duration::from_millis(10) => {
                    self.idle += Duration::from_millis(10);
                }
                None => return,
            }
            let mut mix = [0.0; STEP * 2];
            for (who, voice) in &mut self.voices {
                let volume = self.volume * self.volumes.get(who).copied().unwrap_or(1.0);
                if voice.mix(&mut mix, volume, now) > SPEECH {
                    self.spoke.insert(who.clone(), now);
                }
            }
            for sample in &mut mix {
                // Loud voices together are bent, not cut.
                let loud = sample.abs();
                if loud > 0.8 {
                    *sample = sample.signum() * (0.8 + 0.2 * ((loud - 0.8) / 0.2).tanh());
                }
            }
            let (mut left, mut right) = ([0.0; STEP], [0.0; STEP]);
            for (index, frame) in mix.as_chunks::<2>().0.iter().enumerate() {
                [left[index], right[index]] = *frame;
            }
            for recorder in self.microphone.iter_mut().chain(&mut self.playing) {
                recorder.playing(&left, &right);
            }
            if let Some((output, resampler)) = &mut self.speaker {
                output.write(resampler.push(&mix));
            }
        }
    }

    fn record(&mut self) {
        if let Some(recorder) = &mut self.microphone {
            for (packet, level) in recorder.read() {
                let time = self.times[0];
                self.times[0] += FRAME as u64;
                if self.muted {
                    continue;
                }
                self.frames += 1;
                if self.frames.is_multiple_of(4) {
                    (self.tell)(Heard::Level((level * SCALE).min(1.0)));
                }
                let now = Instant::now();
                if level > SPEECH && self.door.is_open(level * SCALE, now) {
                    self.spoke.insert(self.me.clone(), now);
                }
                match packet {
                    Ok(packet) => {
                        for (packet, time) in self.door.pass(packet, time, level * SCALE, now) {
                            // One or two bytes only say that there is silence.
                            if packet.len() > 2 {
                                (self.tell)(Heard::Spoken(Spoken::Microphone { packet, time }));
                            }
                        }
                    }
                    Err(error) => tracing::warn!("a packet of sound: {error}"),
                }
            }
        }
        if let Some(recorder) = &mut self.playing {
            for (packet, _) in recorder.read() {
                let time = self.times[1];
                self.times[1] += FRAME as u64;
                if let Ok(packet) = packet {
                    (self.tell)(Heard::Spoken(Spoken::Computer { packet, time }));
                }
            }
        }
    }

    fn look_who_speaks(&mut self) {
        self.spoke.retain(|_, at| at.elapsed() < HOLD);
        if !self.spoke.keys().eq(&self.speaking) {
            self.speaking = self.spoke.keys().cloned().collect();
            (self.tell)(Heard::Speaking(self.speaking.clone()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The times of what goes out of packets that are this loud, 20
    /// milliseconds apart.
    fn sent(door: &mut Door, start: Instant, levels: impl IntoIterator<Item = f32>) -> Vec<u64> {
        let step = |(time, level): (u64, f32)| {
            door.pass(vec![1, 2, 3], time, level, start + Duration::from_millis(time * 20))
        };
        (0..).zip(levels).flat_map(step).map(|(_, time)| time).collect()
    }

    #[test]
    fn a_voice_opens_the_door_and_keeps_its_first_sound() {
        let (mut door, start) = (Door::default(), Instant::now());
        door.set(Gate::Voice(0.1), start - Duration::from_secs(1));
        let levels = (0..100).map(|time| if time == 20 { 0.5 } else { 0.01 });
        // From a little before to half a second after it.
        assert_eq!(sent(&mut door, start, levels), (15..=45).collect::<Vec<_>>());
    }

    #[test]
    fn nothing_goes_out_while_no_key_is_held() {
        let (mut door, start) = (Door::default(), Instant::now());
        assert_eq!(sent(&mut door, start, [0.5; 3]), [0, 1, 2]);
        // The end of the last word, and no more.
        door.set(Gate::Closed, start);
        assert_eq!(sent(&mut door, start, [0.5; 50]), (0..=7).collect::<Vec<_>>());
        door.set(Gate::Open, start);
        assert_eq!(sent(&mut door, start, [0.5; 2]), [0, 1]);
    }
}
