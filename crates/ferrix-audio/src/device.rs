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
    pub(crate) fn open() -> Result<Self, AudioError> {
        let device = host().default_output_device().ok_or(AudioError::NoOutput)?;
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

/// Records one channel with [`RATE`].
pub(crate) struct Input {
    _stream: Stream,
    ring: Consumer<f32>,
    resampler: Resampler,
    buffer: Vec<f32>,
    failed: Arc<AtomicBool>,
}

impl Input {
    pub(crate) fn open() -> Result<Self, AudioError> {
        let device = host().default_input_device().ok_or(AudioError::NoInput)?;
        let config = device.default_input_config()?;
        let rate = config.sample_rate();
        let (producer, ring) = RingBuffer::new(rate as usize * 2);
        let failed = Arc::new(AtomicBool::new(false));
        let stream = with_format!(config.sample_format(), input(&device, &config, producer, &failed))?;
        stream.play()?;
        let resampler = Resampler::new(rate, RATE, 1);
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
    mut ring: Producer<f32>,
    failed: &Arc<AtomicBool>,
) -> Result<Stream, AudioError>
where
    f32: FromSample<T>,
{
    let channels = usize::from(config.channels()).max(1);
    let take = move |data: &[T], _: &cpal::InputCallbackInfo| {
        for frame in data.chunks(channels) {
            let sum: f32 = frame.iter().map(|sample| sample.to_sample::<f32>()).sum();
            // Full only if nobody reads any more.
            let _ = ring.push(sum / channels as f32);
        }
    };
    Ok(device.build_input_stream(stream_config(config), take, watch(failed), None)?)
}
