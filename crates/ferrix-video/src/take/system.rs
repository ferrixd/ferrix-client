//! The cameras, screens and windows of this system.

use std::thread;
use std::time::Instant;

use nokhwa::utils::{
    ApiBackend, CameraFormat, CameraIndex, FrameFormat, RequestedFormat, RequestedFormatType,
};

use super::{PATTERN, SCREEN_STEP, Sender, Surface, Taken, Wish, pattern, show};
use crate::VideoError;
use crate::picture::Yuv;

// --- camera ---

/// The names of the cameras that there are.
#[must_use]
pub fn cameras() -> Vec<String> {
    let mut names: Vec<String> = nokhwa::query(ApiBackend::Auto)
        .unwrap_or_default()
        .iter()
        .map(|camera| camera.human_name())
        .collect();
    names.sort();
    names.dedup();
    if cfg!(feature = "pattern") {
        names.push(PATTERN.into());
    }
    names
}

const FORMATS: [FrameFormat; 4] =
    [FrameFormat::MJPEG, FrameFormat::NV12, FrameFormat::YUYV, FrameFormat::RAWRGB];

/// How far a format is from what a call needs: 1280×720 with 30 pictures.
fn distance(format: &CameraFormat) -> (u32, u32, bool) {
    let missing = 30_u32.saturating_sub(format.frame_rate());
    let size = format.resolution();
    let off = size.width().abs_diff(1280) + size.height().abs_diff(720);
    // Few pictures are worse than small ones. RGB is large and has two orders.
    (missing / 8, off, format.format() == FrameFormat::RAWRGB)
}

fn open(index: &CameraIndex) -> Result<nokhwa::Camera, VideoError> {
    let any = RequestedFormat::with_formats(RequestedFormatType::None, &FORMATS);
    let mut camera = nokhwa::Camera::new(index.clone(), any)?;
    let formats = camera.compatible_camera_formats().unwrap_or_default();
    let usable = formats.iter().filter(|format| FORMATS.contains(&format.format()));
    if let Some(best) = usable.min_by_key(|format| distance(format))
        && *best != camera.camera_format()
    {
        let exact = RequestedFormat::with_formats(RequestedFormatType::Exact(*best), &FORMATS);
        camera.set_camera_requset(exact)?;
    }
    camera.open_stream()?;
    Ok(camera)
}

fn read(camera: &mut nokhwa::Camera) -> Result<Yuv, VideoError> {
    let frame = camera.frame()?;
    let (width, height) = (frame.resolution().width(), frame.resolution().height());
    let data = frame.buffer();
    match frame.source_frame_format() {
        FrameFormat::MJPEG => jpeg(data),
        FrameFormat::YUYV => Yuv::from_yuyv(width, height, data),
        FrameFormat::NV12 => Yuv::from_nv12(width, height, data),
        FrameFormat::RAWRGB => Yuv::from_rgb(width, height, data),
        other => Err(VideoError::Format(other.to_string())),
    }
}

fn jpeg(data: &[u8]) -> Result<Yuv, VideoError> {
    use zune_jpeg::zune_core::bytestream::ZCursor;
    let mut decoder = zune_jpeg::JpegDecoder::new(ZCursor::new(data));
    let rgb = decoder.decode().map_err(|error| VideoError::Format(error.to_string()))?;
    let (width, height) =
        decoder.dimensions().ok_or_else(|| VideoError::Format("a picture without a size".into()))?;
    let size = |size: usize| u32::try_from(size).unwrap_or(0);
    Yuv::from_rgb(size(width), size(height), &rgb)
}

pub(super) fn camera(name: &str, wish: &Wish, tell: &impl Fn(Taken)) -> Result<(), VideoError> {
    let mut sender = Sender::new(wish, tell, false);
    let found = nokhwa::query(ApiBackend::Auto).unwrap_or_default();
    if cfg!(feature = "pattern") && (found.is_empty() || name == PATTERN) {
        return pattern(wish, &mut sender);
    }
    if cfg!(target_os = "macos") {
        // Asks this person whether Ferrix may use the camera.
        let (answer, allowed) = std::sync::mpsc::channel();
        nokhwa::nokhwa_initialize(move |yes| {
            let _ = answer.send(yes);
        });
        if !allowed.recv().unwrap_or(false) {
            return Err(VideoError::NoCamera);
        }
    }
    // One camera can have several entries, and only some give pictures.
    let named = found.iter().filter(|camera| camera.human_name() == name);
    let others = found.iter().filter(|camera| camera.human_name() != name);
    let mut result = Err(VideoError::NoCamera);
    for info in named.chain(others) {
        result = open(info.index());
        if result.is_ok() {
            break;
        }
    }
    let mut camera = result?;
    let mut broken = 0;
    while !wish.ends() {
        match read(&mut camera) {
            Ok(picture) => {
                broken = 0;
                sender.new_picture(&picture)?;
            }
            // Some cameras begin with a few broken pictures.
            Err(VideoError::Format(why)) if broken < 30 => {
                tracing::debug!("a picture of the camera: {why}");
                broken += 1;
            }
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

// --- screen ---

/// Under Wayland no program sees a screen without a question of the system.
fn asks() -> bool {
    cfg!(target_os = "linux")
        && (std::env::var_os("WAYLAND_DISPLAY").is_some()
            || std::env::var("XDG_SESSION_TYPE").is_ok_and(|kind| kind == "wayland"))
}

/// The screens and windows that can be shown, screens first.
#[must_use]
pub fn surfaces() -> Vec<Surface> {
    let small = |image: Result<xcap::image::RgbaImage, xcap::XCapError>| {
        let image = image.ok()?;
        let (width, height) = image.dimensions();
        Yuv::from_rgba(width, height, image.as_raw()).ok()?.fit(320, 180).to_picture().ok()
    };
    let mut all = Vec::new();
    for screen in xcap::Monitor::all().unwrap_or_default() {
        let Ok(id) = screen.id() else { continue };
        let name = screen.friendly_name().or_else(|_| screen.name()).unwrap_or_default();
        let picture = if asks() { None } else { small(screen.capture_image()) };
        all.push(Surface { id: format!("screen:{id}"), name, window: false, picture });
    }
    if asks() {
        return all;
    }
    let own = std::process::id();
    for window in xcap::Window::all().unwrap_or_default() {
        let Ok(id) = window.id() else { continue };
        let title = window.title().unwrap_or_default();
        let tiny = window.width().unwrap_or(0) < 64 || window.height().unwrap_or(0) < 64;
        if title.is_empty()
            || tiny
            || window.is_minimized().unwrap_or(false)
            || window.pid().ok() == Some(own)
        {
            continue;
        }
        let picture = small(window.capture_image());
        all.push(Surface { id: format!("window:{id}"), name: title, window: true, picture });
    }
    all
}

pub(super) fn screen(id: &str, wish: &Wish, tell: &impl Fn(Taken)) -> Result<(), VideoError> {
    let mut sender = Sender::new(wish, tell, true);
    let (kind, number) = id.split_once(':').ok_or(VideoError::Gone)?;
    let number: u32 = number.parse().map_err(|_| VideoError::Gone)?;
    if kind == "window" {
        let mut windows = xcap::Window::all()?.into_iter();
        let window = windows.find(|window| window.id().ok() == Some(number)).ok_or(VideoError::Gone)?;
        return poll(wish, &mut sender, || {
            // A window that is put away keeps its last picture.
            if window.is_minimized().unwrap_or(false) { Ok(None) } else { Ok(Some(window.capture_image()?)) }
        });
    }
    let mut screens = xcap::Monitor::all()?.into_iter();
    let screen = screens.find(|screen| screen.id().ok() == Some(number)).ok_or(VideoError::Gone)?;
    if cfg!(target_os = "linux") && !asks() {
        // (The recorder would take as many pictures as it can.)
        return poll(wish, &mut sender, || Ok(Some(screen.capture_image()?)));
    }
    let (recorder, frames) = screen.video_recorder()?;
    recorder.start()?;
    let mut last = Instant::now();
    let result = show(wish, &mut sender, |wait| {
        loop {
            use std::sync::mpsc::RecvTimeoutError;
            match frames.recv_timeout(wait) {
                Ok(_) if last.elapsed() < SCREEN_STEP => {}
                Ok(frame) => {
                    last = Instant::now();
                    return Yuv::from_rgba(frame.width, frame.height, &frame.raw).map(Some);
                }
                Err(RecvTimeoutError::Timeout) => return Ok(None),
                Err(RecvTimeoutError::Disconnected) => return Err(VideoError::Gone),
            }
        }
    });
    let _ = recorder.stop();
    result
}

fn poll<T: Fn(Taken)>(
    wish: &Wish,
    sender: &mut Sender<'_, T>,
    mut take: impl FnMut() -> Result<Option<xcap::image::RgbaImage>, xcap::XCapError>,
) -> Result<(), VideoError> {
    let mut next = Instant::now();
    let mut last: Option<Vec<u8>> = None;
    show(wish, sender, |_| {
        thread::sleep(next.saturating_duration_since(Instant::now()));
        next = Instant::now() + SCREEN_STEP;
        let Some(image) = take()? else { return Ok(None) };
        let (width, height) = image.dimensions();
        let data = image.into_raw();
        if last.as_ref() == Some(&data) {
            return Ok(None);
        }
        let picture = Yuv::from_rgba(width, height, &data)?;
        last = Some(data);
        Ok(Some(picture))
    })
}

#[cfg(test)]
mod tests {
    use nokhwa::utils::Resolution;

    use super::*;

    #[test]
    fn good_formats_win() {
        let format =
            |width, height, kind, rate| CameraFormat::new(Resolution::new(width, height), kind, rate);
        let best = format(1280, 720, FrameFormat::MJPEG, 30);
        let formats = [
            format(1920, 1080, FrameFormat::MJPEG, 30),
            format(1280, 720, FrameFormat::YUYV, 10),
            best,
            format(640, 480, FrameFormat::YUYV, 30),
        ];
        assert_eq!(formats.iter().min_by_key(|format| distance(format)), Some(&best));
    }
}
