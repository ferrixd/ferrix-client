//! VP8, which every browser can read.

use std::num::NonZeroU32;

use vpx_rs::enc::ctrl::{EncoderControlSet, Vp8ScreenContentMode};
use vpx_rs::enc::{
    CodecId as Encodes, EncoderConfig, EncoderFrameFlags, EncodingDeadline, ErrorResilient, KeyFrameMode,
    Packet, RateControl, Timebase,
};
use vpx_rs::image::UVImagePlanes;
use vpx_rs::{DecodedImageData, ImageFormat, YUVImageData};

use crate::VideoError;
use crate::picture::{Picture, Yuv, planes};

/// The steps of the time of pictures.
pub(crate) const RATE: u32 = 90_000;

/// The largest picture that is accepted.
const LARGEST: u32 = 4096;

/// Turns pictures of one size into VP8.
pub(crate) struct Encoder {
    encoder: vpx_rs::Encoder<u8>,
    width: u32,
    height: u32,
    kbps: u32,
    last: i64,
}

impl Encoder {
    pub(crate) fn new(width: u32, height: u32, kbps: u32, screen: bool) -> Result<Self, VideoError> {
        let steps = Timebase { num: NonZeroU32::MIN, den: NonZeroU32::new(RATE).unwrap_or(NonZeroU32::MIN) };
        let rate = RateControl::ConstantBitRate(kbps);
        let mut config = EncoderConfig::<u8>::new(Encodes::VP8, width, height, steps, rate)?;
        let cores = std::thread::available_parallelism().map_or(1, usize::from);
        config.threads =
            if width * height > 640 * 480 { u32::try_from(cores / 2).unwrap_or(1).clamp(1, 4) } else { 1 };
        config.lag_in_frames = 0;
        config.error_resilient = ErrorResilient::DEFAULT;
        // Whole pictures come when somebody needs one.
        config.kf_mode = KeyFrameMode::Disabled;
        config.rc_undershoot_pct = 100;
        config.rc_overshoot_pct = 15;
        // A camera can leave out a picture if there is no room for it.
        config.rc_dropframe_thresh = if screen { 0 } else { 30 };
        let mut encoder = vpx_rs::Encoder::new(config)?;
        // A whole picture may take the room of so many others, in percent.
        encoder.codec_control_set(EncoderControlSet::MaxIntraBitratePct(if screen { 3000 } else { 900 }))?;
        encoder.codec_control_set(EncoderControlSet::CpuUsed(if screen { -8 } else { -6 }))?;
        if screen {
            encoder.codec_control_set(EncoderControlSet::Vp8ScreenContentMode(Vp8ScreenContentMode::On))?;
        }
        Ok(Self { encoder, width, height, kbps, last: -1 })
    }

    /// Whether this encoder is good for pictures of this size.
    pub(crate) const fn fits(&self, picture: &Yuv) -> bool {
        self.width == picture.width && self.height == picture.height
    }

    pub(crate) const fn kbps(&self) -> u32 {
        self.kbps
    }

    /// Encodes a picture that belongs to this time. Nothing comes out if the
    /// encoder leaves it out.
    pub(crate) fn encode(
        &mut self,
        picture: &Yuv,
        time: i64,
        whole: bool,
    ) -> Result<Option<Vec<u8>>, VideoError> {
        let time = time.max(self.last + 1);
        let duration = if self.last < 0 { u64::from(RATE / 30) } else { (time - self.last).unsigned_abs() };
        self.last = time;
        let image = YUVImageData::from_raw_data(
            ImageFormat::I420,
            picture.width as usize,
            picture.height as usize,
            &picture.data,
        )?;
        let flags = if whole { EncoderFrameFlags::FORCE_KF } else { EncoderFrameFlags::empty() };
        let packets = self.encoder.encode(time, duration, image, EncodingDeadline::Realtime, flags)?;
        let mut data = None;
        for packet in packets {
            if let Packet::CompressedFrame(frame) = packet {
                data = Some(frame.data);
            }
        }
        Ok(data)
    }
}

/// Whether a VP8 frame can be shown without the ones before.
pub(crate) fn is_whole(data: &[u8]) -> bool {
    data.len() >= 10 && data[0] & 1 == 0 && data[3..6] == [0x9d, 0x01, 0x2a]
}

/// Turns VP8 into pictures.
pub(crate) struct Decoder {
    decoder: vpx_rs::Decoder,
    /// Nothing can be shown before the next whole picture.
    waits: bool,
}

impl Decoder {
    pub(crate) fn new() -> Result<Self, VideoError> {
        let decoder = vpx_rs::Decoder::new(vpx_rs::DecoderConfig::new(vpx_rs::dec::CodecId::VP8, 0, 0))?;
        Ok(Self { decoder, waits: true })
    }

    /// Something is missing before the next frame.
    pub(crate) const fn lost(&mut self) {
        self.waits = true;
    }

    pub(crate) const fn waits(&self) -> bool {
        self.waits
    }

    /// Decodes a frame. Returns nothing while a whole picture is missing.
    pub(crate) fn decode(&mut self, data: &[u8]) -> Result<Option<Picture>, VideoError> {
        if is_whole(data) {
            let size = |at: usize| u32::from(u16::from_le_bytes([data[at], data[at + 1]]) & 0x3fff);
            if size(6) > LARGEST || size(8) > LARGEST {
                return Err(VideoError::Format("a picture is too large".into()));
            }
            self.waits = false;
        }
        if self.waits {
            return Ok(None);
        }
        let result = self.decoder.decode(data);
        let images = match result {
            Ok(images) => images,
            Err(error) => {
                self.waits = true;
                return Err(error.into());
            }
        };
        let mut picture = None;
        for image in images {
            let (width, height) = (image.width(), image.height());
            let DecodedImageData::Data8b(data) = image.data() else { continue };
            let found = data.planes();
            let UVImagePlanes::Separate(uv) = &found.uv else { continue };
            let stride = |stride: usize| u32::try_from(stride).unwrap_or(0);
            picture = Some(planes(
                width,
                height,
                (found.y, stride(found.y_stride())),
                (uv.u, stride(uv.u_stride())),
                (uv.v, stride(uv.v_stride())),
            )?);
        }
        Ok(picture)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A bright square that moves over a colored ground.
    fn scene(step: u32) -> Yuv {
        let rgba: Vec<u8> = (0..320 * 240_u32)
            .flat_map(|n| {
                let (x, y) = (n % 320, n / 320);
                let inside = x.wrapping_sub(step * 4) < 60 && (80..140).contains(&y);
                if inside { [250, 240, 80, 255] } else { [(x / 2) as u8, 60, 120, 255] }
            })
            .collect();
        Yuv::from_rgba(320, 240, &rgba).unwrap()
    }

    fn difference(a: &Picture, b: &Picture) -> f64 {
        let sum: u64 = a.rgbx.iter().zip(&b.rgbx).map(|(a, b)| u64::from(a.abs_diff(*b))).sum();
        sum as f64 / a.rgbx.len() as f64
    }

    #[test]
    fn a_moving_picture_survives() {
        for screen in [false, true] {
            let mut encoder = Encoder::new(320, 240, 500, screen).unwrap();
            let mut decoder = Decoder::new().unwrap();
            let mut size = 0;
            for step in 0..30 {
                let Some(data) = encoder.encode(&scene(step), i64::from(step) * 3000, false).unwrap() else {
                    continue;
                };
                assert_eq!(is_whole(&data), step == 0, "{step}");
                size += data.len();
                let picture = decoder.decode(&data).unwrap().unwrap();
                let wanted = scene(step).to_picture().unwrap();
                assert!(difference(&picture, &wanted) < 6.0, "{step}: {}", difference(&picture, &wanted));
            }
            assert!(size < 120_000, "{size}");
        }
    }

    #[test]
    fn waits_for_a_whole_picture() {
        let mut encoder = Encoder::new(320, 240, 500, false).unwrap();
        let mut decoder = Decoder::new().unwrap();
        let first = encoder.encode(&scene(0), 0, false).unwrap().unwrap();
        let second = encoder.encode(&scene(1), 3000, false).unwrap().unwrap();
        assert!(decoder.decode(&second).unwrap().is_none());
        assert!(decoder.decode(&first).unwrap().is_some());
        decoder.lost();
        assert!(decoder.decode(&second).unwrap().is_none() && decoder.waits());
        let whole = encoder.encode(&scene(2), 6000, true).unwrap().unwrap();
        assert!(is_whole(&whole));
        assert!(decoder.decode(&whole).unwrap().is_some());
    }

    #[test]
    fn odd_data_does_no_harm() {
        let mut decoder = Decoder::new().unwrap();
        assert!(decoder.decode(&[]).unwrap().is_none());
        assert!(decoder.decode(&[0, 0, 0, 0x9d, 1, 0x2a, 255, 0x3f, 255, 0x3f, 1, 2]).is_err());
        let _ = decoder.decode(&[0, 0, 0, 0x9d, 1, 0x2a, 64, 0, 64, 0, 1, 2, 3]);
        let mut encoder = Encoder::new(320, 240, 500, false).unwrap();
        let mut whole = encoder.encode(&scene(0), 0, false).unwrap().unwrap();
        for at in (10..whole.len()).step_by(7) {
            whole[at] ^= 0x55;
        }
        let _ = decoder.decode(&whole);
    }
}
