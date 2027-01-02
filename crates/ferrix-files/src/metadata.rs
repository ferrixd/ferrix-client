//! What pictures and videos tell beside what they show: the place, the time,
//! the device, and who owns it.
//!
//! It is taken out without touching the picture itself, so nothing gets
//! worse. A file that is not understood is left as it is.

/// Takes out what a picture or video tells about its making. `None` if there
/// was nothing, or if this kind of file is not known.
#[must_use]
pub fn strip(data: &[u8]) -> Option<Vec<u8>> {
    let clean = if data.starts_with(b"\xff\xd8\xff") {
        jpeg(data)?
    } else if data.starts_with(PNG) {
        png(data)?
    } else if data.starts_with(b"RIFF") && data.get(8..12) == Some(b"WEBP") {
        webp(data)?
    } else if data.get(4..8) == Some(b"ftyp") && is_film(data.get(8..12)?) {
        film(data)?
    } else {
        return None;
    };
    (clean != data).then_some(clean)
}

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";

fn take(data: &[u8], at: usize, length: usize) -> Option<&[u8]> {
    data.get(at..at.checked_add(length)?)
}

fn be16(data: &[u8], at: usize) -> Option<usize> {
    take(data, at, 2)?.try_into().ok().map(|b| usize::from(u16::from_be_bytes(b)))
}

fn be32(data: &[u8], at: usize) -> Option<usize> {
    take(data, at, 4)?.try_into().ok().and_then(|b| usize::try_from(u32::from_be_bytes(b)).ok())
}

fn le32(data: &[u8], at: usize) -> Option<usize> {
    take(data, at, 4)?.try_into().ok().and_then(|b| usize::try_from(u32::from_le_bytes(b)).ok())
}

/// Keeps what is needed to draw the picture, its colors, and how it has to be
/// turned.
fn jpeg(data: &[u8]) -> Option<Vec<u8>> {
    let mut out = data.get(..2)?.to_vec();
    let mut at = 2;
    loop {
        if *data.get(at)? != 0xff {
            return None;
        }
        let marker = *data.get(at + 1)?;
        // Bytes to fill up may stand before a marker.
        if marker == 0xff {
            at += 1;
            continue;
        }
        let length = be16(data, at + 2)?;
        let segment = take(data, at, length + 2)?;
        let content = segment.get(4..)?;
        match marker {
            // The picture itself. What comes after its end, such as a second
            // picture or a video, is left out.
            0xda => {
                out.extend_from_slice(scans(data, at)?);
                return Some(out);
            }
            0xe1 if content.starts_with(b"Exif\0\0") => {
                if let Some(turn) = orientation(&content[6..]).filter(|turn| (2..=8).contains(turn)) {
                    out.extend_from_slice(&turned(turn));
                }
            }
            0xe2 if content.starts_with(b"ICC_PROFILE\0") => out.extend_from_slice(segment),
            0xe0 if content.starts_with(b"JFIF\0") => {
                // Without the small picture that may be in it.
                out.extend_from_slice(&[0xff, 0xe0, 0, 16]);
                out.extend_from_slice(content.get(..12)?);
                out.extend_from_slice(&[0, 0]);
            }
            0xee if content.starts_with(b"Adobe") => out.extend_from_slice(segment),
            0xe0..=0xef | 0xfe => {}
            _ => out.extend_from_slice(segment),
        }
        at += length + 2;
    }
}

/// From the first scan up to the end of the picture.
fn scans(data: &[u8], from: usize) -> Option<&[u8]> {
    let mut at = from + 2 + be16(data, from + 2)?;
    loop {
        at += data.get(at..)?.iter().position(|byte| *byte == 0xff)?;
        match *data.get(at + 1)? {
            0xd9 => return data.get(from..at + 2),
            // A byte of the picture, or a mark to start anew within it.
            0 | 0xd0..=0xd7 => at += 2,
            0xff => at += 1,
            _ => at += 2 + be16(data, at + 2)?,
        }
    }
}

/// How the picture has to be turned, from the data of the camera.
fn orientation(tiff: &[u8]) -> Option<u8> {
    let little = match tiff.get(..2)? {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    let two = |at: usize| {
        let bytes: [u8; 2] = take(tiff, at, 2)?.try_into().ok()?;
        Some(if little { u16::from_le_bytes(bytes) } else { u16::from_be_bytes(bytes) })
    };
    let start = if little { le32(tiff, 4)? } else { be32(tiff, 4)? };
    let count = usize::from(two(start)?);
    let entry = (0..count).map(|n| start + 2 + n * 12).find(|at| two(*at) == Some(0x0112))?;
    u8::try_from(two(entry + 8)?).ok()
}

/// The data of a camera with nothing but how to turn the picture.
fn turned(turn: u8) -> [u8; 36] {
    let mut all = *b"\xff\xe1\0\x22Exif\0\0MM\0*\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\0\0\0\0\0\0\0";
    all[29] = turn;
    all
}

fn png(data: &[u8]) -> Option<Vec<u8>> {
    let mut out = PNG.to_vec();
    let mut at = PNG.len();
    loop {
        let length = be32(data, at)?;
        let chunk = take(data, at, length.checked_add(12)?)?;
        let kind = &chunk[4..8];
        if !matches!(kind, b"tEXt" | b"zTXt" | b"iTXt" | b"eXIf" | b"tIME") {
            out.extend_from_slice(chunk);
        }
        if kind == b"IEND" {
            return Some(out);
        }
        at += chunk.len();
    }
}

fn webp(data: &[u8]) -> Option<Vec<u8>> {
    let end = le32(data, 4)?.checked_add(8)?.min(data.len());
    let mut out = data.get(..12)?.to_vec();
    let mut at = 12;
    while at + 8 <= end {
        let length = le32(data, at + 4)?;
        let whole = length.checked_add(8 + (length & 1))?;
        let kind = take(data, at, 4)?;
        if !matches!(kind, b"EXIF" | b"XMP ") {
            let from = out.len();
            out.extend_from_slice(take(data, at, 8 + length)?);
            out.resize(from + whole, 0);
            if kind == b"VP8X" {
                // It says whether those two are there.
                *out.get_mut(from + 8)? &= !0b0000_1100;
            }
        }
        at += whole;
    }
    let size = u32::try_from(out.len() - 8).ok()?;
    out[4..8].copy_from_slice(&size.to_le_bytes());
    Some(out)
}

/// Pictures of this family need the same boxes that hold the rest in videos.
fn is_film(brand: &[u8]) -> bool {
    !matches!(brand, b"heic" | b"heix" | b"hevc" | b"mif1" | b"msf1" | b"avif" | b"avis")
}

/// Everything stays where it is, because other parts of the file say where
/// they are: the boxes are only emptied.
fn film(data: &[u8]) -> Option<Vec<u8>> {
    let mut out = data.to_vec();
    let length = out.len();
    boxes(&mut out, 0, length, 0)?;
    Some(out)
}

fn boxes(data: &mut [u8], mut at: usize, end: usize, depth: u8) -> Option<()> {
    while at + 8 <= end {
        let (head, length) = match be32(data, at)? {
            0 => (8, end - at),
            1 => (16, be32(data, at + 12).filter(|_| be32(data, at + 8) == Some(0))?),
            length => (8, length),
        };
        let stop = at.checked_add(length).filter(|stop| length >= head && *stop <= end)?;
        let kind: [u8; 4] = take(data, at + 4, 4)?.try_into().ok()?;
        match &kind {
            b"moov" | b"trak" | b"mdia" if depth < 4 => boxes(data, at + head, stop, depth + 1)?,
            b"udta" | b"meta" | b"uuid" => {
                data[at + 4..at + 8].copy_from_slice(b"free");
                data[at + head..stop].fill(0);
            }
            // When it was made and changed stands first in these.
            b"mvhd" | b"tkhd" | b"mdhd" => {
                let times = if *data.get(at + head)? == 1 { 16 } else { 8 };
                data.get_mut(at + head + 4..at + head + 4 + times)?.fill(0);
            }
            _ => {}
        }
        at = stop;
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::picture;

    fn exif(turn: u8) -> Vec<u8> {
        let mut out = turned(turn).to_vec();
        out.extend_from_slice(b"GPS 52.5 13.4");
        out[3] += 13;
        out
    }

    #[test]
    fn a_photo_forgets_where_it_was() {
        let plain = picture::photo(40, 20, vec![90; 40 * 20 * 4]).unwrap().data;
        let mut photo = plain[..2].to_vec();
        photo.extend(exif(6));
        photo.extend_from_slice(b"\xff\xfe\0\x06anna");
        photo.extend_from_slice(&plain[2..]);
        photo.extend_from_slice(b"second picture of anna");
        let clean = strip(&photo).unwrap();
        let has = |text: &[u8]| clean.windows(text.len()).any(|part| part == text);
        assert!(!has(b"GPS") && !has(b"anna"));
        // It still has to be turned.
        let shown = picture::shrink(&clean, 100).unwrap();
        assert_eq!((shown.width, shown.height), (20, 40));
        assert_eq!(strip(&clean), None);
    }

    #[test]
    fn other_pictures_too() {
        let plain = picture::from_pixels(4, 4, vec![1; 64]).unwrap();
        let mut png = plain[..33].to_vec();
        png.extend_from_slice(b"\0\0\0\x04tEXtannaCRC!");
        png.extend_from_slice(&plain[33..]);
        assert_eq!(strip(&png), Some(plain.clone()));
        assert_eq!(strip(&plain), None);

        let webp = b"RIFF\x24\0\0\0WEBPVP8X\x02\0\0\0\x08xEXIF\x03\0\0\0gps\0VP8 \0\0\0\0";
        assert_eq!(strip(webp).unwrap(), b"RIFF\x16\0\0\0WEBPVP8X\x02\0\0\0\0xVP8 \0\0\0\0");
    }

    #[test]
    fn videos_keep_their_places() {
        let mut film =
            b"\0\0\0\x0cftypisom\0\0\0\x2cmoov\0\0\0\x14mvhd\0\0\0\0\x01\x02\x03\x04\x05\x06\x07\x08"
                .to_vec();
        film.extend_from_slice(b"\0\0\0\x10udta+52.5+13\0\0\0\x0amdatxx");
        let clean = strip(&film).unwrap();
        assert_eq!(clean.len(), film.len());
        assert!(clean.ends_with(b"\0\0\0\x10free\0\0\0\0\0\0\0\0\0\0\0\x0amdatxx"));
        assert_eq!(&clean[32..40], &[0; 8]);
    }

    #[test]
    fn broken_files_stay_as_they_are() {
        for data in
            [&b"\xff\xd8\xff"[..], b"\xff\xd8\xff\xe1\xff\xff", PNG, b"RIFF\0\0\0\0WEBP", b"text", b""]
        {
            let _ = strip(data);
        }
        let whole = picture::photo(8, 8, vec![9; 256]).unwrap().data;
        for end in 0..whole.len() {
            assert_eq!(strip(&whole[..end]), None, "{end}");
        }
    }
}
