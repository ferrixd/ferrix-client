//! Pictures, and how to get from one kind to another.

use yuv::{
    BufferStoreMut, YuvBiPlanarImage, YuvConversionMode, YuvPackedImage, YuvPlanarImage, YuvPlanarImageMut,
    YuvRange, YuvStandardMatrix,
};

use crate::VideoError;

/// What VP8 works with, and what web browsers do with it.
const RANGE: YuvRange = YuvRange::Limited;
const MATRIX: YuvStandardMatrix = YuvStandardMatrix::Bt601;

/// A picture for the screen: four bytes for each pixel, the last one without
/// a meaning.
#[derive(Clone, PartialEq, Eq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub rgbx: Vec<u8>,
}

impl std::fmt::Debug for Picture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Picture({}×{})", self.width, self.height)
    }
}

/// A picture for a codec: brightness, then colors with half the size. Width
/// and height are even.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Yuv {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) data: Vec<u8>,
}

impl Yuv {
    fn new(width: u32, height: u32) -> Self {
        let (width, height) = (width & !1, height & !1);
        let size = width as usize * height as usize;
        Self { width, height, data: vec![0; size * 3 / 2] }
    }

    /// Lets `fill` write into the planes.
    fn made(
        width: u32,
        height: u32,
        fill: impl FnOnce(&mut YuvPlanarImageMut<'_, u8>) -> Result<(), yuv::YuvError>,
    ) -> Result<Self, VideoError> {
        let mut picture = Self::new(width, height);
        if picture.data.is_empty() {
            return Err(VideoError::Format("an empty picture".into()));
        }
        let (width, height) = (picture.width, picture.height);
        let size = width as usize * height as usize;
        let (y, colors) = picture.data.split_at_mut(size);
        let (u, v) = colors.split_at_mut(size / 4);
        fill(&mut YuvPlanarImageMut {
            y_plane: BufferStoreMut::Borrowed(y),
            y_stride: width,
            u_plane: BufferStoreMut::Borrowed(u),
            u_stride: width / 2,
            v_plane: BufferStoreMut::Borrowed(v),
            v_stride: width / 2,
            width,
            height,
        })
        .map_err(|error| VideoError::Format(error.to_string()))?;
        Ok(picture)
    }

    /// Takes a picture with four bytes for each pixel.
    pub(crate) fn from_rgba(width: u32, height: u32, rgba: &[u8]) -> Result<Self, VideoError> {
        Self::made(width, height, |to| {
            yuv::rgba_to_yuv420(to, rgba, width * 4, RANGE, MATRIX, YuvConversionMode::Balanced)
        })
    }

    pub(crate) fn from_rgb(width: u32, height: u32, rgb: &[u8]) -> Result<Self, VideoError> {
        Self::made(width, height, |to| {
            yuv::rgb_to_yuv420(to, rgb, width * 3, RANGE, MATRIX, YuvConversionMode::Balanced)
        })
    }

    /// Many cameras give this.
    pub(crate) fn from_yuyv(width: u32, height: u32, data: &[u8]) -> Result<Self, VideoError> {
        let (width, height) = (width & !1, height & !1);
        Self::made(width, height, |to| {
            yuv::yuyv422_to_yuv420(to, &YuvPackedImage { yuy: data, yuy_stride: width * 2, width, height })
        })
    }

    pub(crate) fn from_nv12(width: u32, height: u32, data: &[u8]) -> Result<Self, VideoError> {
        let size = width as usize * height as usize;
        let (Some(y_plane), Some(uv_plane)) = (data.get(..size), data.get(size..)) else {
            return Err(VideoError::Format("a picture is cut off".into()));
        };
        let image = YuvBiPlanarImage { y_plane, y_stride: width, uv_plane, uv_stride: width, width, height };
        let mut rgba = vec![0; size * 4];
        yuv::yuv_nv12_to_rgba(&image, &mut rgba, width * 4, RANGE, MATRIX, YuvConversionMode::Balanced)
            .map_err(|error| VideoError::Format(error.to_string()))?;
        Self::from_rgba(width, height, &rgba)
    }

    pub(crate) fn to_picture(&self) -> Result<Picture, VideoError> {
        let (width, height) = (self.width, self.height);
        let size = width as usize * height as usize;
        let (y, colors) = self.data.split_at(size);
        let (u, v) = colors.split_at(size / 4);
        planes(width, height, (y, width), (u, width / 2), (v, width / 2))
    }

    /// The same picture, smaller, so that it fits. It never gets larger.
    pub(crate) fn fit(&self, width: u32, height: u32) -> Self {
        let scale =
            (f64::from(width) / f64::from(self.width)).min(f64::from(height) / f64::from(self.height));
        if scale >= 1.0 {
            return self.clone();
        }
        let even = |size: u32| ((f64::from(size) * scale / 2.0).round() as u32 * 2).max(2);
        let mut out = Self::new(even(self.width), even(self.height));
        let (from, to) = (self.planes(), out.planes());
        for (from, to) in from.into_iter().zip(to) {
            shrink(&self.data[from.2..], from.0, from.1, &mut out.data[to.2..], to.0, to.1);
        }
        out
    }

    /// Width, height and start of each plane.
    fn planes(&self) -> [(usize, usize, usize); 3] {
        let (width, height) = (self.width as usize, self.height as usize);
        let size = width * height;
        [(width, height, 0), (width / 2, height / 2, size), (width / 2, height / 2, size + size / 4)]
    }
}

/// Makes a picture out of three planes with their strides.
pub(crate) fn planes(
    width: u32,
    height: u32,
    y: (&[u8], u32),
    u: (&[u8], u32),
    v: (&[u8], u32),
) -> Result<Picture, VideoError> {
    let image = YuvPlanarImage {
        y_plane: y.0,
        y_stride: y.1,
        u_plane: u.0,
        u_stride: u.1,
        v_plane: v.0,
        v_stride: v.1,
        width,
        height,
    };
    let mut rgbx = vec![0; width as usize * height as usize * 4];
    yuv::yuv420_to_rgba(&image, &mut rgbx, width * 4, RANGE, MATRIX)
        .map_err(|error| VideoError::Format(error.to_string()))?;
    Ok(Picture { width, height, rgbx })
}

/// Which pixels make up a new one, and how much of each.
fn shares(from: usize, to: usize) -> Vec<(usize, Vec<f32>)> {
    let step = from as f64 / to as f64;
    (0..to)
        .map(|index| {
            let (start, end) = (index as f64 * step, (index + 1) as f64 * step);
            let first = start as usize;
            let last = (end.ceil() as usize).min(from);
            let share = |pixel: usize| {
                let covered = (pixel as f64 + 1.0).min(end) - (pixel as f64).max(start);
                (covered / step) as f32
            };
            (first, (first..last).map(share).collect())
        })
        .collect()
}

/// Makes one plane smaller. Each new pixel is the average of what it covers.
fn shrink(from: &[u8], width: usize, height: usize, to: &mut [u8], new_width: usize, new_height: usize) {
    let columns = shares(width, new_width);
    let rows = shares(height, new_height);
    let mut line = vec![0.0_f32; width];
    for ((first, weights), out) in rows.iter().zip(to.chunks_exact_mut(new_width)) {
        line.fill(0.0);
        for (row, weight) in weights.iter().enumerate() {
            let source = &from[(first + row) * width..][..width];
            for (sum, pixel) in line.iter_mut().zip(source) {
                *sum += f32::from(*pixel) * weight;
            }
        }
        for ((first, weights), out) in columns.iter().zip(out) {
            let sum: f32 = line[*first..].iter().zip(weights).map(|(pixel, weight)| pixel * weight).sum();
            *out = (sum + 0.5) as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: &[u8], b: &[u8]) -> bool {
        a.iter().zip(b).take(3).all(|(a, b)| a.abs_diff(*b) < 6)
    }

    #[test]
    fn colors_stay() {
        for color in [[200, 30, 40, 255], [10, 220, 60, 255], [0, 0, 255, 255], [255; 4]] {
            let rgba: Vec<u8> = color.iter().copied().cycle().take(64 * 48 * 4).collect();
            let yuv = Yuv::from_rgba(64, 48, &rgba).unwrap();
            assert!(close(&yuv.to_picture().unwrap().rgbx, &color), "{color:?}");
            let rgb: Vec<u8> = color[..3].iter().copied().cycle().take(64 * 48 * 3).collect();
            assert_eq!(Yuv::from_rgb(64, 48, &rgb).unwrap().data, yuv.data);
        }
        // Gray as cameras give it.
        let yuyv: Vec<u8> = [126, 128].iter().copied().cycle().take(64 * 48 * 2).collect();
        assert!(close(&Yuv::from_yuyv(64, 48, &yuyv).unwrap().to_picture().unwrap().rgbx, &[128, 128, 128]));
        let mut nv12 = vec![126; 64 * 48];
        nv12.resize(64 * 48 * 3 / 2, 128);
        assert!(close(&Yuv::from_nv12(64, 48, &nv12).unwrap().to_picture().unwrap().rgbx, &[128, 128, 128]));
        assert!(Yuv::from_nv12(64, 48, &nv12[..100]).is_err());
        assert!(Yuv::from_rgba(64, 48, &nv12).is_err());
        assert!(Yuv::from_rgba(0, 48, &nv12).is_err());
    }

    #[test]
    fn odd_sizes_lose_a_line() {
        let yuv = Yuv::from_rgba(65, 49, &vec![9; 65 * 49 * 4]).unwrap();
        assert_eq!((yuv.width, yuv.height, yuv.data.len()), (64, 48, 64 * 48 * 3 / 2));
    }

    #[test]
    fn smaller_pictures_are_averages() {
        // The left half is black, the right one white.
        let rgba: Vec<u8> =
            (0..1920 * 1080).flat_map(|n| [if n % 1920 < 960 { 0 } else { 255 }; 4]).collect();
        let yuv = Yuv::from_rgba(1920, 1080, &rgba).unwrap();
        let small = yuv.fit(1280, 720);
        assert_eq!((small.width, small.height), (1280, 720));
        let picture = small.to_picture().unwrap();
        assert!(close(&picture.rgbx[100 * 4..], &[0; 3]) && close(&picture.rgbx[1200 * 4..], &[255; 3]));
        assert_eq!(yuv.fit(4000, 4000).data, yuv.data);
        let thin = yuv.fit(100, 1000);
        assert_eq!((thin.width, thin.height), (100, 56));
    }
}
