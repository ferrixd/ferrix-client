//! Pictures of strangers, made small and harmless.
//!
//! They are decoded here, in Rust and with limits, and encoded anew. The
//! toolkit never sees what came over the network.

use std::io::Cursor;

use image::{DynamicImage, ImageDecoder as _, ImageFormat, ImageReader, Limits};

/// The most pixels on a side; larger pictures are not decoded.
const MAX_SIDE: u32 = 16_384;
const MAX_MEMORY: u64 = 256 * 1024 * 1024;

/// A picture to show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    pub mime: &'static str,
    pub data: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

/// Decodes a picture and scales it so that no side is longer than `side`.
/// Moving pictures stand still.
#[must_use]
pub fn shrink(data: &[u8], side: u32) -> Option<Picture> {
    let image = decode(data)?;
    let image =
        if image.width() > side || image.height() > side { image.thumbnail(side, side) } else { image };
    encode(&image)
}

/// A square picture of a person, `side` pixels wide, from the middle.
#[must_use]
pub fn avatar(data: &[u8], side: u32) -> Option<Picture> {
    encode(&decode(data)?.resize_to_fill(side, side, image::imageops::FilterType::Triangle))
}

/// A picture from raw pixels, such as the clipboard has.
#[must_use]
pub fn from_pixels(width: u32, height: u32, rgba: Vec<u8>) -> Option<Vec<u8>> {
    let image = DynamicImage::ImageRgba8(image::RgbaImage::from_raw(width, height, rgba)?);
    let mut out = Cursor::new(Vec::new());
    image.write_to(&mut out, ImageFormat::Png).ok()?;
    Some(out.into_inner())
}

/// A photo from the raw pixels of a camera; what would be seen through does
/// not count.
#[must_use]
pub fn photo(width: u32, height: u32, rgbx: Vec<u8>) -> Option<Picture> {
    let image = DynamicImage::ImageRgba8(image::RgbaImage::from_raw(width, height, rgbx)?);
    encode(&DynamicImage::ImageRgb8(image.to_rgb8()))
}

pub(crate) fn decode(data: &[u8]) -> Option<DynamicImage> {
    let mut reader = ImageReader::new(Cursor::new(data)).with_guessed_format().ok()?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    limits.max_alloc = Some(MAX_MEMORY);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().ok()?;
    // Cameras write how the picture has to be turned.
    let turn = decoder.orientation().ok();
    let mut image = DynamicImage::from_decoder(decoder).ok()?;
    if let Some(turn) = turn {
        image.apply_orientation(turn);
    }
    Some(image)
}

fn encode(image: &DynamicImage) -> Option<Picture> {
    let mut out = Cursor::new(Vec::new());
    let mime = if image.color().has_alpha() {
        DynamicImage::ImageRgba8(image.to_rgba8()).write_to(&mut out, ImageFormat::Png).ok()?;
        "image/png"
    } else {
        let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 88);
        image.to_rgb8().write_with_encoder(encoder).ok()?;
        "image/jpeg"
    };
    Some(Picture { mime, data: out.into_inner(), width: image.width(), height: image.height() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_get_small() {
        let png = from_pixels(400, 100, vec![200; 400 * 100 * 4]).unwrap();
        let small = shrink(&png, 200).unwrap();
        assert_eq!((small.width, small.height, small.mime), (200, 50, "image/png"));
        let face = avatar(&png, 64).unwrap();
        assert_eq!((face.width, face.height), (64, 64));
        assert_eq!(shrink(b"<svg onload=x>", 100), None);
        assert_eq!(shrink(&png[..60], 100), None);
    }
}
