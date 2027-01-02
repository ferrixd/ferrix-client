//! Microphone and loudspeakers.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use cpal::traits::{DeviceTrait as _, HostTrait as _, StreamTrait as _};
use cpal::{
    BufferSize, ErrorKind, FromSample, SampleFormat, SizedSample, Stream, StreamConfig, SupportedBufferSize,
    SupportedStreamConfig,
};
use rtrb::{Consumer, Producer, RingBuffer};

use crate::{AudioError, RATE, Resampler};

/// PulseAudio and PipeWire speak the same protocol, which works better than
/// ALSA on top of them. Without either, there is ALSA.
#[cfg(any(target_os = "linux", target_os = "freebsd"))]
fn host() -> cpal::Host {
    let pulse = cpal::host_from_id(cpal::HostId::PulseAudio).ok();
    pulse.filter(|host| host.default_output_device().is_some()).unwrap_or_else(cpal::default_host)
}

#[cfg(not(any(target_os = "linux", target_os = "freebsd")))]
fn host() -> cpal::Host {
    cpal::default_host()
}

/// The names of the devices that there are.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Devices {
    pub microphones: Vec<String>,
    pub speakers: Vec<String>,
}

/// What a loudspeaker plays, as PulseAudio lists it among the microphones.
const MONITOR: &str = ".monitor";

fn name(device: &cpal::Device) -> Option<String> {
    Some(device.description().ok()?.name().to_owned())
}

fn is_monitor(device: &cpal::Device) -> bool {
    device.id().is_ok_and(|id| id.to_string().ends_with(MONITOR))
}

/// ALSA also lists its plugins, such as one that throws all sound away. Only
/// cards and the sound servers are for people.
fn is_device(device: &cpal::Device) -> bool {
    device.id().is_ok_and(|id| {
        id.to_string().strip_prefix("alsa:").is_none_or(|name| {
            matches!(name, "pulse" | "pipewire")
                || name.starts_with("sysdefault:")
                || name.starts_with("plughw:")
        })
    })
}

impl Devices {
    /// Asks the system. This can take a moment.
    #[must_use]
    pub fn list() -> Self {
        let host = host();
        let names = |devices: Vec<cpal::Device>| {
            let mut names: Vec<String> = devices.iter().filter_map(name).collect();
            names.sort();
            names.dedup();
            names
        };
        let inputs = host
            .input_devices()
            .into_iter()
            .flatten()
            .filter(|device| is_device(device) && !is_monitor(device));
        let outputs = host.output_devices().into_iter().flatten().filter(is_device);
        Self { microphones: names(inputs.collect()), speakers: names(outputs.collect()) }
    }
}

/// Where sound is recorded from.
#[derive(Debug, Clone, Copy)]
pub(crate) enum From<'a> {
    /// A microphone by its name; that of the system if there is no such one.
    Microphone(&'a str),
    /// What this loudspeaker plays.
    Speaker(&'a str),
}

fn speaker(host: &cpal::Host, wanted: &str) -> Option<cpal::Device> {
    let find = || {
        let mut all = host.output_devices().ok()?.filter(is_device);
        all.find(|device| name(device).is_some_and(|name| name == wanted))
    };
    (!wanted.is_empty()).then(find).flatten().or_else(|| host.default_output_device())
}

fn source(from: From<'_>) -> Option<cpal::Device> {
    let host = host();
    match from {
        From::Microphone(wanted) => {
            let find = || {
                let mut all =
                    host.input_devices().ok()?.filter(|device| is_device(device) && !is_monitor(device));
                all.find(|device| name(device).is_some_and(|name| name == wanted))
            };
            (!wanted.is_empty()).then(find).flatten().or_else(|| host.default_input_device())
        }
        From::Speaker(wanted) => {
            let speaker = speaker(&host, wanted)?;
            if cfg!(any(target_os = "linux", target_os = "freebsd")) {
                let monitor = format!("{}{MONITOR}", speaker.id().ok()?);
                host.input_devices()
                    .ok()?
                    .find(|device| device.id().is_ok_and(|id| id.to_string() == monitor))
            } else {
                // Recording from a loudspeaker gives what it plays.
                Some(speaker)
            }
        }
    }
}

/// On Linux, the buffers of the system can be seconds long if nobody asks for
/// less. Elsewhere they are short anyway.
fn stream_config(supported: &SupportedStreamConfig) -> StreamConfig {
    let mut config = supported.config();
    if cfg!(any(target_os = "linux", target_os = "freebsd"))
        && let SupportedBufferSize::Range { min, max } = supported.buffer_size()
    {
        config.buffer_size = BufferSize::Fixed((config.sample_rate / 50).clamp(*min, *max));
    }
    config
}

/// Tells whether the device is gone.
fn watch(failed: &Arc<AtomicBool>) -> impl FnMut(cpal::Error) + Send + 'static + use<> {
    let failed = Arc::clone(failed);
    move |error| match error.kind() {
        ErrorKind::DeviceChanged | ErrorKind::Xrun | ErrorKind::RealtimeDenied => {
            tracing::debug!("sound: {error}");
        }
        _ => {
            if !failed.swap(true, Ordering::Relaxed) {
                tracing::warn!("sound: {error}");
            }
        }
    }
}

/// Calls a generic function with the type of the samples.
macro_rules! with_format {
    ($format:expr, $call:ident($($argument:expr),*)) => {
        match $format {
            SampleFormat::F32 => $call::<f32>($($argument),*),
            SampleFormat::F64 => $call::<f64>($($argument),*),
            SampleFormat::I8 => $call::<i8>($($argument),*),
            SampleFormat::I16 => $call::<i16>($($argument),*),
            SampleFormat::I32 => $call::<i32>($($argument),*),
            SampleFormat::U8 => $call::<u8>($($argument),*),
            SampleFormat::U16 => $call::<u16>($($argument),*),
            SampleFormat::U32 => $call::<u32>($($argument),*),
            other => Err(AudioError::Format(format!("{other}"))),
        }
    };
}

/// Plays two channels.
pub(crate) struct Output {
    _stream: Stream,
    ring: Producer<f32>,
    size: usize,
    rate: u32,
    played: Arc<AtomicU64>,
    failed: Arc<AtomicBool>,
}

impl Output {
    /// Opens the device of this name, or that of the system.
    pub(crate) fn open(name: &str) -> Result<Self, AudioError> {
        let device = speaker(&host(), name).ok_or(AudioError::NoOutput)?;
        let config = device.default_output_config()?;
        let rate = config.sample_rate();
        // Half a second, so that a busy computer does not matter. The rest
        // leaves room for one large packet.
        let size = rate as usize;
        let (ring, consumer) = RingBuffer::new(size * 2);
        let (played, failed) = (Arc::new(AtomicU64::new(0)), Arc::new(AtomicBool::new(false)));
        let stream = with_format!(
            config.sample_format(),
            output(&device, &config, consumer, Arc::clone(&played), &failed)
        )?;
        stream.play()?;
        Ok(Self { _stream: stream, ring, size, rate, played, failed })
    }

    pub(crate) const fn rate(&self) -> u32 {
        self.rate
    }

    fn waiting(&self) -> usize {
        self.size * 2 - self.ring.slots()
    }

    /// How long it plays what it has.
    pub(crate) fn lead(&self) -> Duration {
        Duration::from_secs_f64(self.waiting() as f64 / f64::from(self.rate * 2))
    }

    pub(crate) fn wants(&self) -> bool {
        self.waiting() < self.size
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.waiting() == 0
    }

    pub(crate) fn write(&mut self, samples: &[f32]) {
        for sample in samples {
            if self.ring.push(*sample).is_err() {
                return;
            }
        }
    }

    pub(crate) fn played(&self) -> Duration {
        Duration::from_secs_f64(self.played.load(Ordering::Relaxed) as f64 / f64::from(self.rate))
    }

    pub(crate) fn failed(&self) -> bool {
        self.failed.load(Ordering::Relaxed)
    }
}

fn output<T: SizedSample + FromSample<f32>>(
    device: &cpal::Device,
    config: &SupportedStreamConfig,
    mut ring: Consumer<f32>,
    played: Arc<AtomicU64>,
    failed: &Arc<AtomicBool>,
) -> Result<Stream, AudioError> {
    let channels = usize::from(config.channels()).max(1);
    let fill = move |data: &mut [T], _: &cpal::OutputCallbackInfo| {
        let mut count = 0;
        for frame in data.chunks_mut(channels) {
            let sound = ring.pop().ok().zip(ring.pop().ok());
            count += u64::from(sound.is_some());
            let (left, right) = sound.unwrap_or_default();
            frame.fill(T::from_sample(0.0));
            if let [only] = frame {
                *only = T::from_sample(f32::midpoint(left, right));
            } else {
                frame[0] = T::from_sample(left);
                frame[1] = T::from_sample(right);
            }
        }
        played.fetch_add(count, Ordering::Relaxed);
    };
    Ok(device.build_output_stream(stream_config(config), fill, watch(failed), None)?)
}

/// Records one or two channels with [`RATE`].
pub(crate) struct Input {
    _stream: Stream,
    ring: Consumer<f32>,
    resampler: Resampler,
    buffer: Vec<f32>,
    failed: Arc<AtomicBool>,
}

impl Input {
    pub(crate) fn open(from: From<'_>, stereo: bool) -> Result<Self, AudioError> {
        let device = source(from).ok_or(AudioError::NoInput)?;
        let config = match device.default_input_config() {
            Err(_) if matches!(from, From::Speaker(_)) => device.default_output_config()?,
            config => config?,
        };
        let rate = config.sample_rate();
        let (producer, ring) = RingBuffer::new(rate as usize * 2);
        let failed = Arc::new(AtomicBool::new(false));
        let stream =
            with_format!(config.sample_format(), input(&device, &config, stereo, producer, &failed))?;
        stream.play()?;
        let resampler = Resampler::new(rate, RATE, if stereo { 2 } else { 1 });
        Ok(Self { _stream: stream, ring, resampler, buffer: Vec::new(), failed })
    }

    /// What was recorded since the last time.
    pub(crate) fn read(&mut self) -> &[f32] {
        self.buffer.clear();
        while let Ok(sample) = self.ring.pop() {
            self.buffer.push(sample);
        }
        self.resampler.push(&self.buffer)
    }

    pub(crate) fn failed(&self) -> bool {
        self.failed.load(Ordering::Relaxed)
    }
}

fn input<T: SizedSample>(
    device: &cpal::Device,
    config: &SupportedStreamConfig,
    stereo: bool,
    mut ring: Producer<f32>,
    failed: &Arc<AtomicBool>,
) -> Result<Stream, AudioError>
where
    f32: FromSample<T>,
{
    let channels = usize::from(config.channels()).max(1);
    let take = move |data: &[T], _: &cpal::InputCallbackInfo| {
        for frame in data.chunks(channels) {
            // Full only if nobody reads any more.
            if stereo {
                if ring.slots() >= 2 {
                    let left = frame[0].to_sample::<f32>();
                    let _ = ring.push(left);
                    let _ = ring.push(frame.get(1).map_or(left, |right| right.to_sample::<f32>()));
                }
                continue;
            }
            let sum: f32 = frame.iter().map(|sample| sample.to_sample::<f32>()).sum();
            let _ = ring.push(sum / channels as f32);
        }
    };
    Ok(device.build_input_stream(stream_config(config), take, watch(failed), None)?)
}
