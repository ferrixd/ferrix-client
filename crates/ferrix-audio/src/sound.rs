//! Reads sound out of a file.

use std::io::Cursor;
use std::sync::Arc;
use std::time::Duration;

use opus::Channels;
use symphonia::core::codecs::audio::well_known::CODEC_ID_OPUS;
use symphonia::core::codecs::audio::{AudioCodecParameters, AudioDecoder, AudioDecoderOptions};
use symphonia::core::errors::Error;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::packet::Packet;
use symphonia::core::units::{Time, TimeBase};

use crate::{AudioError, RATE};

/// The longest packet of Opus, 120 milliseconds, in two channels.
const LONGEST: usize = 5760 * 2;

enum Decoder {
    Opus(opus::Decoder),
    Other(Box<dyn AudioDecoder>),
}

/// Sound in two channels, piece by piece.
pub struct Sound {
    data: Arc<[u8]>,
    format: Box<dyn FormatReader>,
    decoder: Decoder,
    track: u32,
    base: Option<TimeBase>,
    rate: u32,
    duration: Option<Duration>,
    /// Frames that are left out because playing starts later.
    skip: u64,
    samples: Vec<f32>,
    raw: Vec<f32>,
}

fn failed(error: impl std::fmt::Display) -> AudioError {
    AudioError::Format(error.to_string())
}

impl Sound {
    /// Opens a file. What it is shows its content, whatever its name is.
    pub fn open(data: Arc<[u8]>) -> Result<Self, AudioError> {
        let stream = MediaSourceStream::new(Box::new(Cursor::new(Arc::clone(&data))), Default::default());
        let options = (FormatOptions::default(), MetadataOptions::default());
        let format = symphonia::default::get_probe()
            .probe(&Hint::new(), stream, options.0, options.1)
            .map_err(failed)?;
        let track = format.default_track(TrackType::Audio).ok_or_else(|| failed("no sound in it"))?;
        let parameters = track.codec_params.as_ref().and_then(|p| p.audio());
        let parameters = parameters.ok_or_else(|| failed("unknown format"))?;
        let (decoder, rate) = decoder(parameters)?;
        // What the encoder puts before the sound. Not every container says it
        // for each packet, but the header of Opus always does.
        let skip = match (&decoder, parameters.extra_data.as_deref()) {
            (
                Decoder::Opus(_),
                Some(&[b'O', b'p', b'u', b's', b'H', b'e', b'a', b'd', _, _, low, high, ..]),
            ) => u64::from(u16::from_le_bytes([low, high])),
            _ => 0,
        };
        let base = track.time_base;
        let duration = track.duration.zip(base).and_then(|(duration, base)| base.calc_duration(duration));
        let duration = duration.map(|time| Duration::from_secs_f64(time.as_secs_f64().max(0.0)));
        let track = track.id;
        let (samples, raw) = (Vec::new(), vec![0.0; LONGEST]);
        Ok(Self { data, format, decoder, track, base, rate, duration, skip, samples, raw })
    }

    #[must_use]
    pub const fn rate(&self) -> u32 {
        self.rate
    }

    /// Some files do not say it.
    #[must_use]
    pub const fn duration(&self) -> Option<Duration> {
        self.duration
    }

    /// Goes to this time. Only right after opening.
    pub fn seek(&mut self, to: Duration) {
        if to.is_zero() {
            return;
        }
        let all = (to.as_secs_f64() * f64::from(self.rate)) as u64;
        let time = Time::try_from_secs_f64(to.as_secs_f64());
        let sought = time.and_then(|time| {
            self.format.seek(SeekMode::Accurate, SeekTo::Time { time, track_id: Some(self.track) }).ok()
        });
        match sought.zip(self.base) {
            Some((place, base)) => {
                let late = place.required_ts.get() - place.actual_ts.get();
                self.skip = frames(u64::try_from(late).unwrap_or(0), base, self.rate);
            }
            // Recordings of browsers have no index: read them from the start.
            None => {
                if let Ok(again) = Self::open(Arc::clone(&self.data)) {
                    *self = Self { skip: again.skip + all, ..again };
                }
            }
        }
    }

    /// The next samples, in two channels; `None` at the end.
    #[expect(clippy::should_implement_trait, reason = "it lends its samples")]
    pub fn next(&mut self) -> Option<&[f32]> {
        loop {
            let packet = match self.format.next_packet() {
                Ok(Some(packet)) => packet,
                Ok(None) => return None,
                Err(error) => {
                    tracing::debug!("the sound ends early: {error}");
                    return None;
                }
            };
            if packet.track_id != self.track || !self.decode(&packet) {
                continue;
            }
            let frames = (self.samples.len() / 2) as u64;
            let skip = self.skip.min(frames);
            self.skip -= skip;
            self.samples.drain(..skip as usize * 2);
            if !self.samples.is_empty() {
                return Some(&self.samples);
            }
        }
    }

    /// Returns whether there is something in `samples` now.
    fn decode(&mut self, packet: &Packet) -> bool {
        self.samples.clear();
        match &mut self.decoder {
            Decoder::Opus(decoder) => {
                let count = match decoder.decode_float(&packet.data, &mut self.raw, false) {
                    Ok(count) => count,
                    Err(error) => {
                        tracing::debug!("a packet is damaged: {error}");
                        return false;
                    }
                };
                let trim = |ticks: u64| self.base.map_or(0, |base| frames(ticks, base, RATE) as usize);
                let end = count.saturating_sub(trim(packet.trim_end.get()));
                self.samples.extend_from_slice(&self.raw[..end * 2]);
            }
            Decoder::Other(decoder) => {
                let decoded = match decoder.decode(packet) {
                    Ok(decoded) => decoded,
                    Err(Error::IoError(_) | Error::DecodeError(_)) => return false,
                    Err(error) => {
                        tracing::debug!("the sound cannot be decoded: {error}");
                        return false;
                    }
                };
                let channels = decoded.spec().channels().count().max(1);
                decoded.copy_to_vec_interleaved(&mut self.raw);
                let both = self.raw.chunks_exact(channels);
                self.samples.extend(both.flat_map(|frame| [frame[0], frame[usize::from(channels > 1)]]));
            }
        }
        true
    }
}

fn decoder(parameters: &AudioCodecParameters) -> Result<(Decoder, u32), AudioError> {
    if parameters.codec == CODEC_ID_OPUS {
        // libopus makes two channels out of one by itself.
        return Ok((Decoder::Opus(opus::Decoder::new(RATE, Channels::Stereo)?), RATE));
    }
    let rate = parameters.sample_rate.ok_or_else(|| failed("no sample rate"))?;
    let options = AudioDecoderOptions::default();
    let decoder =
        symphonia::default::get_codecs().make_audio_decoder(parameters, &options).map_err(failed)?;
    Ok((Decoder::Other(decoder), rate))
}

/// Ticks of a file as frames of sound.
fn frames(ticks: u64, base: TimeBase, rate: u32) -> u64 {
    let (numer, denom) = (u128::from(base.numer.get()), u128::from(base.denom.get()));
    u64::try_from(u128::from(ticks) * numer * u128::from(rate) / denom).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tone of a second and a half, made with ffmpeg 6.
    const FILES: [(&str, &[u8]); 5] = [
        ("webm", include_bytes!("../tests/tone.webm")),
        ("m4a", include_bytes!("../tests/tone.m4a")),
        ("mp3", include_bytes!("../tests/tone.mp3")),
        ("wav", include_bytes!("../tests/tone.wav")),
        ("ogg", include_bytes!("../tests/tone.ogg")),
    ];

    fn length(sound: &mut Sound) -> f64 {
        let mut count = 0;
        while let Some(part) = sound.next() {
            count += part.len() / 2;
        }
        count as f64 / f64::from(sound.rate())
    }

    #[test]
    fn plays_what_browsers_and_phones_record() {
        for (name, data) in FILES {
            let mut sound = Sound::open(data.into()).unwrap();
            let all = length(&mut sound);
            // Some formats keep a little silence of the encoder.
            assert!((1.45..1.65).contains(&all), "{name}: {all}");
            let mut sound = Sound::open(data.into()).unwrap();
            sound.seek(Duration::from_secs(1));
            let rest = length(&mut sound);
            assert!((0.4..0.65).contains(&rest), "{name}: {rest}");
        }
    }

    #[test]
    fn refuses_everything_else() {
        assert!(Sound::open(b"no sound at all".as_slice().into()).is_err());
        assert!(Sound::open([].as_slice().into()).is_err());
    }
}
