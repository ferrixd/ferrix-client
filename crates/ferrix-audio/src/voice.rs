//! Voice messages: Opus in Ogg, and a waveform for the message.

use std::time::Duration;

use ogg::{PacketWriteEndInfo, PacketWriter};
use opus::{Application, Bitrate, Channels, Encoder};

use crate::AudioError;

/// The rate of everything that is encoded.
pub const RATE: u32 = 48_000;
/// The longest voice message.
pub const MAX_VOICE: Duration = Duration::from_mins(10);

/// 20 milliseconds.
const FRAME: usize = 960;
/// A level for each 50 milliseconds.
const LEVEL: usize = 2_400;
const BARS: usize = 48;
/// Any number will do, as there is only one stream.
const SERIAL: u32 = 0x6665_7272;

/// A voice message that is complete.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recording {
    /// An Ogg file.
    pub data: Vec<u8>,
    pub duration: Duration,
    /// What the tag `+ferrix.chat/voice` says about it.
    pub tag: String,
}

pub(crate) struct VoiceEncoder {
    encoder: Encoder,
    writer: PacketWriter<'static, Vec<u8>>,
    /// Samples that do not fill a frame yet.
    rest: Vec<f32>,
    /// The packet before, as only the last one is marked.
    packet: Option<(Vec<u8>, u64)>,
    frames: u64,
    skip: u64,
    samples: u64,
    levels: Vec<f32>,
    loudness: (f32, usize),
}

impl VoiceEncoder {
    pub(crate) fn new() -> Result<Self, AudioError> {
        let mut encoder = Encoder::new(RATE, Channels::Mono, Application::Voip)?;
        encoder.set_bitrate(Bitrate::Bits(32_000))?;
        let skip = u16::try_from(encoder.get_lookahead()?).unwrap_or(312);
        let mut voice = Self {
            encoder,
            writer: PacketWriter::new(Vec::new()),
            rest: Vec::new(),
            packet: None,
            frames: 0,
            skip: u64::from(skip),
            samples: 0,
            levels: Vec::new(),
            loudness: (0.0, 0),
        };
        let mut head = b"OpusHead\x01\x01".to_vec();
        head.extend(skip.to_le_bytes());
        head.extend(RATE.to_le_bytes());
        head.extend([0, 0, 0]);
        let mut tags = b"OpusTags".to_vec();
        tags.extend(6u32.to_le_bytes());
        tags.extend(b"Ferrix");
        tags.extend(0u32.to_le_bytes());
        voice.write(head, PacketWriteEndInfo::EndPage, 0)?;
        voice.write(tags, PacketWriteEndInfo::EndPage, 0)?;
        Ok(voice)
    }

    fn write(&mut self, packet: Vec<u8>, end: PacketWriteEndInfo, time: u64) -> Result<(), AudioError> {
        let written = self.writer.write_packet(packet, SERIAL, end, time);
        written.map_err(|error| AudioError::Format(error.to_string()))
    }

    pub(crate) fn time(&self) -> Duration {
        Duration::from_millis(self.samples * 1000 / u64::from(RATE))
    }

    /// Adds samples with [`RATE`] and tells the levels.
    pub(crate) fn push(&mut self, samples: &[f32], tell: impl Fn(Duration, f32)) -> Result<(), AudioError> {
        for sample in samples {
            self.samples += 1;
            self.loudness.0 += sample * sample;
            self.loudness.1 += 1;
            if self.loudness.1 == LEVEL {
                let level = level((self.loudness.0 / LEVEL as f32).sqrt());
                self.loudness = (0.0, 0);
                self.levels.push(level);
                tell(self.time(), level);
            }
        }
        self.rest.extend_from_slice(samples);
        let full = self.rest.len() / FRAME * FRAME;
        for frame in self.rest.drain(..full).collect::<Vec<_>>().chunks(FRAME) {
            self.encode(frame)?;
        }
        Ok(())
    }

    fn encode(&mut self, frame: &[f32]) -> Result<(), AudioError> {
        let packet = self.encoder.encode_vec_float(frame, 1500)?;
        self.frames += 1;
        let time = self.frames * FRAME as u64;
        if let Some((packet, time)) = self.packet.replace((packet, time)) {
            // A page for each second.
            let end = if self.frames.is_multiple_of(50) {
                PacketWriteEndInfo::EndPage
            } else {
                PacketWriteEndInfo::NormalPacket
            };
            self.write(packet, end, time)?;
        }
        Ok(())
    }

    pub(crate) fn finish(mut self) -> Result<Recording, AudioError> {
        let end = self.samples + self.skip;
        // The encoder is late by `skip`, so a little more has to go in.
        while self.frames * (FRAME as u64) < end {
            let mut frame = std::mem::take(&mut self.rest);
            frame.resize(FRAME, 0.0);
            self.encode(&frame)?;
        }
        if let Some((packet, _)) = self.packet.take() {
            self.write(packet, PacketWriteEndInfo::EndStream, end)?;
        }
        let duration = self.time();
        let tag = format!("{}.{}", duration.as_millis(), bars(&self.levels));
        Ok(Recording { data: self.writer.into_inner(), duration, tag })
    }
}

/// From -50 to 0 decibels.
fn level(rms: f32) -> f32 {
    ((20.0 * rms.max(1e-6).log10() + 50.0) / 50.0).clamp(0.0, 1.0)
}

/// The waveform: the highest level in each part, as digits from `0` to `v`.
fn bars(levels: &[f32]) -> String {
    if levels.is_empty() {
        return String::new();
    }
    let bar = |n: usize| {
        let start = n * levels.len() / BARS;
        let end = ((n + 1) * levels.len() / BARS).max(start + 1);
        levels[start..end.min(levels.len())].iter().copied().fold(0.0, f32::max)
    };
    let bars: Vec<f32> = (0..BARS).map(bar).collect();
    let top = bars.iter().copied().fold(0.0, f32::max);
    let scale = if top > 0.0 { 31.0 / top } else { 0.0 };
    bars.iter().filter_map(|bar| char::from_digit((bar * scale).round() as u32, 32)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Sound;

    fn record(seconds: f32) -> Recording {
        let mut encoder = VoiceEncoder::new().unwrap();
        let count = (RATE as f32 * seconds) as usize;
        // Loud, then quiet.
        let tone = |n: usize| (n as f32 * 0.06).sin() * if n < count / 2 { 0.5 } else { 0.01 };
        for part in (0..count).map(tone).collect::<Vec<_>>().chunks(700) {
            encoder.push(part, |_, _| {}).unwrap();
        }
        encoder.finish().unwrap()
    }

    #[test]
    fn a_recording_can_be_played() {
        let recording = record(3.21);
        assert_eq!(recording.duration.as_millis(), 3210);
        let (time, bars) = recording.tag.split_once('.').unwrap();
        assert_eq!((time, bars.len()), ("3210", 48));
        assert!(bars.starts_with("vvv") && !bars.ends_with('v'), "{bars}");
        if let Some(path) = std::env::var_os("FERRIX_WRITE_VOICE") {
            std::fs::write(path, &recording.data).unwrap();
        }

        let mut sound = Sound::open(recording.data.into()).unwrap();
        assert_eq!(sound.rate(), RATE);
        let mut samples = Vec::new();
        while let Some(part) = sound.next() {
            samples.extend_from_slice(part);
        }
        // Exactly as long as what was recorded, in two channels.
        assert_eq!(samples.len(), (3.21 * RATE as f32) as usize * 2);
        let loudness = |part: &[f32]| (part.iter().map(|s| s * s).sum::<f32>() / part.len() as f32).sqrt();
        assert!((loudness(&samples[20_000..100_000]) - 0.353).abs() < 0.03);
        assert!(loudness(&samples[200_000..300_000]) < 0.02);
    }

    #[test]
    fn can_start_in_the_middle() {
        let recording = record(4.0);
        let mut sound = Sound::open(recording.data.into()).unwrap();
        sound.seek(Duration::from_secs(3));
        let mut count = 0;
        while let Some(part) = sound.next() {
            count += part.len() / 2;
        }
        assert!(count.abs_diff(RATE as usize) < 2000, "{count}");
    }

    #[test]
    fn nothing_was_recorded() {
        let recording = VoiceEncoder::new().unwrap().finish().unwrap();
        assert_eq!((recording.duration, recording.tag.as_str()), (Duration::ZERO, "0."));
    }

    #[test]
    fn bars_are_like_those_of_the_web_client() {
        assert_eq!(bars(&[0.5; 48]), "v".repeat(48));
        assert_eq!(bars(&[0.0; 3]), "0".repeat(48));
        // Computed by the code of the web client.
        let rising: Vec<f32> = (0..100).map(|n| n as f32 / 99.0).collect();
        assert_eq!(bars(&rising), "012233455678899abbcddeefghhiijkklmmnoopqqrssttuv");
    }
}
