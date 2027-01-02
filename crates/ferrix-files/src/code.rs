//! QR codes: links for another device, without typing.

use image::DynamicImage;
use qrcodegen::{QrCode, QrCodeEcc};

use crate::picture;

/// Pixels for one field, and fields that stay empty around the code.
const FIELD: i32 = 8;
const MARGIN: i32 = 4;
/// Larger pictures only take longer.
const MAX_SIDE: u32 = 1600;

/// A code with this text as a PNG, or `None` if the text is too long.
#[must_use]
pub fn draw(text: &str) -> Option<Vec<u8>> {
    let code = QrCode::encode_text(text, QrCodeEcc::Medium).ok()?;
    let side = (code.size() + 2 * MARGIN) * FIELD;
    let mut pixels = Vec::new();
    for y in 0..side {
        for x in 0..side {
            let dark = code.get_module(x / FIELD - MARGIN, y / FIELD - MARGIN);
            pixels.extend_from_slice(if dark { &[0, 0, 0, 255] } else { &[255; 4] });
        }
    }
    let side = u32::try_from(side).ok()?;
    picture::from_pixels(side, side, pixels)
}

/// The text of the first code in a picture file.
#[must_use]
pub fn read(data: &[u8]) -> Option<String> {
    find(&picture::decode(data)?)
}

/// The text of the first code in the raw pixels of a camera.
#[must_use]
pub fn read_pixels(width: u32, height: u32, rgbx: Vec<u8>) -> Option<String> {
    find(&DynamicImage::ImageRgba8(image::RgbaImage::from_raw(width, height, rgbx)?))
}

fn find(image: &DynamicImage) -> Option<String> {
    let small;
    let image = if image.width().max(image.height()) > MAX_SIDE {
        small = image.thumbnail(MAX_SIDE, MAX_SIDE);
        &small
    } else {
        image
    };
    let gray = image.to_luma8();
    let (width, height) = (usize::try_from(gray.width()).ok()?, usize::try_from(gray.height()).ok()?);
    let mut prepared =
        rqrr::PreparedImage::prepare_from_greyscale(width, height, |x, y| gray.as_raw()[y * width + x]);
    prepared.detect_grids().into_iter().find_map(|grid| grid.decode().ok()).map(|(_, text)| text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_drawn_can_be_read() {
        let link = "ircs://irc.example.org/rust,caf%C3%A9?key=geheim";
        let code = draw(link).unwrap();
        assert_eq!(read(&code).as_deref(), Some(link));
        assert_eq!(read(&picture::from_pixels(50, 50, vec![255; 10_000]).unwrap()), None);
        assert_eq!(draw(&"x".repeat(5000)), None);
    }
}
