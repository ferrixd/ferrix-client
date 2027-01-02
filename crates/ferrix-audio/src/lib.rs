//! Sound: plays what is in files, and records voice messages.
//!
//! [`Audio`] owns the devices. They are only open while something is played
//! or recorded. [`Talk`] is the same for a call.

mod device;
mod jitter;
mod resample;
mod sound;
mod talk;
mod tone;
mod voice;

use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::Duration;

pub use device::Devices;
pub use resample::Resampler;
pub use sound::Sound;
pub use talk::{Gate, Heard, Spoken, Talk};
pub use tone::{Ringing, Tone, chime};
pub use voice::{MAX_VOICE, RATE, Recording};

use device::{Input, Output};
use voice::VoiceEncoder;

/// How often sound is handed on. The buffers hold much more than this.
const TICK: Duration = Duration::from_millis(20);

#[derive(Debug, thiserror::Error)]
pub enum AudioError {
    #[error("there is no microphone")]
    NoInput,
    #[error("there are no loudspeakers")]
    NoOutput,
    #[error("the device does not work: {0}")]
    Device(#[from] cpal::Error),
    /// Nothing that can be played.
    #[error("this sound cannot be played: {0}")]
    Format(String),
    #[error("{0}")]
    Codec(#[from] opus::Error),
}

#[derive(Debug)]
enum Command {
    Play { id: String, data: Arc<[u8]>, at: Duration },
    Stop,
    Record,
    Finish,
    Discard,
}

/// What happens with the sound.
#[derive(Debug)]
pub enum Event {
    Playing {
        id: String,
        at: Duration,
        of: Option<Duration>,
    },
    /// It was stopped at this time; `None` at its end.
    Stopped {
        id: String,
        at: Option<Duration>,
    },
    CannotPlay {
        id: String,
        error: AudioError,
    },
    /// The level is between 0 and 1.
    Recording {
        time: Duration,
        level: f32,
    },
    Recorded(Recording),
    CannotRecord(AudioError),
}

/// Plays one sound at a time, or records one.
#[derive(Debug)]
pub struct Audio(Sender<Command>);

impl Audio {
    /// The thread ends with this value.
    pub fn start(tell: impl Fn(Event) + Send + 'static) -> Self {
        let (sender, commands) = channel();
        let run = move || Runner { tell, now: Now::Nothing }.run(&commands);
        if let Err(error) = thread::Builder::new().name("ferrix-audio".into()).spawn(run) {
            tracing::error!("no thread for the sound: {error}");
        }
        Self(sender)
    }

    /// Plays a file from this time on, instead of what is played now.
    pub fn play(&self, id: String, data: Arc<[u8]>, at: Duration) {
        self.send(Command::Play { id, data, at });
    }

    pub fn stop(&self) {
        self.send(Command::Stop);
    }

    /// Starts to record a voice message.
    pub fn record(&self) {
        self.send(Command::Record);
    }

    /// Ends the recording, which then comes as [`Event::Recorded`].
    pub fn finish(&self) {
        self.send(Command::Finish);
    }

    pub fn discard(&self) {
        self.send(Command::Discard);
    }

    fn send(&self, command: Command) {
        let _ = self.0.send(command);
    }
}

enum Now {
    Nothing,
    Play {
        id: String,
        sound: Sound,
        output: Output,
        resampler: Resampler,
        from: Duration,
        ended: bool,
        tick: u32,
    },
    Record {
        input: Input,
        encoder: VoiceEncoder,
    },
}

struct Runner<F> {
    tell: F,
    now: Now,
}

impl<F: Fn(Event)> Runner<F> {
    fn run(mut self, commands: &Receiver<Command>) {
        loop {
            let command = if matches!(self.now, Now::Nothing) {
                commands.recv().map_err(|_| RecvTimeoutError::Disconnected)
            } else {
                commands.recv_timeout(TICK)
            };
            match command {
                Ok(command) => self.command(command),
                Err(RecvTimeoutError::Timeout) => self.tick(),
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    fn command(&mut self, command: Command) {
        match command {
            Command::Play { id, data, at } => {
                self.stop();
                match play(data, at) {
                    Ok((sound, output, resampler)) => {
                        let of = sound.duration();
                        (self.tell)(Event::Playing { id: id.clone(), at, of });
                        self.now =
                            Now::Play { id, sound, output, resampler, from: at, ended: false, tick: 0 };
                        self.tick();
                    }
                    Err(error) => (self.tell)(Event::CannotPlay { id, error }),
                }
            }
            Command::Stop if matches!(self.now, Now::Play { .. }) => self.stop(),
            Command::Record => {
                self.stop();
                let start = || Ok((Input::open(device::From::Microphone(""), false)?, VoiceEncoder::new()?));
                match start() {
                    Ok((input, encoder)) => self.now = Now::Record { input, encoder },
                    Err(error) => (self.tell)(Event::CannotRecord(error)),
                }
            }
            Command::Finish => self.finish(),
            Command::Discard if matches!(self.now, Now::Record { .. }) => self.now = Now::Nothing,
            Command::Stop | Command::Discard => {}
        }
    }

    fn stop(&mut self) {
        if let Now::Play { id, output, from, .. } = std::mem::replace(&mut self.now, Now::Nothing) {
            (self.tell)(Event::Stopped { id, at: Some(from + output.played()) });
        }
    }

    fn finish(&mut self) {
        let Now::Record { mut input, mut encoder } = std::mem::replace(&mut self.now, Now::Nothing) else {
            return;
        };
        let result = encoder.push(input.read(), |_, _| {}).and_then(|()| encoder.finish());
        match result {
            Ok(recording) => (self.tell)(Event::Recorded(recording)),
            Err(error) => (self.tell)(Event::CannotRecord(error)),
        }
    }

    fn tick(&mut self) {
        match &mut self.now {
            Now::Nothing => {}
            Now::Play { id, sound, output, resampler, from, ended, tick } => {
                while !*ended && output.wants() {
                    match sound.next() {
                        Some(samples) => output.write(resampler.push(samples)),
                        None => *ended = true,
                    }
                }
                if (*ended && output.is_empty()) || output.failed() {
                    let at = output.failed().then(|| *from + output.played());
                    (self.tell)(Event::Stopped { id: id.clone(), at });
                    self.now = Now::Nothing;
                    return;
                }
                *tick += 1;
                if tick.is_multiple_of(5) {
                    let at = *from + output.played();
                    (self.tell)(Event::Playing { id: id.clone(), at, of: sound.duration() });
                }
            }
            Now::Record { input, encoder } => {
                let tell = &self.tell;
                let level = |time, level| tell(Event::Recording { time, level });
                if let Err(error) = encoder.push(input.read(), level) {
                    (self.tell)(Event::CannotRecord(error));
                    self.now = Now::Nothing;
                } else if encoder.time() >= MAX_VOICE || input.failed() {
                    self.finish();
                }
            }
        }
    }
}

fn play(data: Arc<[u8]>, at: Duration) -> Result<(Sound, Output, Resampler), AudioError> {
    let mut sound = Sound::open(data)?;
    sound.seek(at);
    let output = Output::open("")?;
    let resampler = Resampler::new(sound.rate(), output.rate(), 2);
    Ok((sound, output, resampler))
}
