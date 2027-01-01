//! Takes pictures: from a camera, or from the screen.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use nokhwa::utils::{
    ApiBackend, CameraFormat, CameraIndex, FrameFormat, RequestedFormat, RequestedFormatType,
};

use crate::VideoError;
use crate::codec::{Encoder, RATE};
use crate::picture::{Picture, Yuv};

/// The time between two pictures of a screen.
const SCREEN_STEP: Duration = Duration::from_millis(66);
const CAMERA_STEP: Duration = Duration::from_millis(33);

/// The largest picture that this person sees of their own.
const PREVIEW: (u32, u32) = (960, 540);

/// A screen that stands still is sent again so many times, as each time it
/// gets sharper.
const SHARPER: u32 = 8;

/// The bits a second change at most this often: a new encoder starts with a
/// whole picture.
const LOWER: Duration = Duration::from_secs(1);
const HIGHER: Duration = Duration::from_secs(5);

/// What a camera or a screen gives.
#[derive(Debug)]
pub enum Taken {
    /// For this person themselves.
    Picture(Picture),
    /// For everybody else: VP8, with its time in 1/90000 s.
    Encoded { data: Vec<u8>, time: u64 },
    /// It does not work, and ends.
    Trouble(VideoError),
}

/// Something that can be shown to others.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Surface {
    /// Names it for [`Taking::screen`].
    pub id: String,
    pub name: String,
    pub window: bool,
    /// How it looks right now, if that can be found out without a question.
    pub picture: Option<Picture>,
}

#[derive(Debug, Default)]
struct Wish {
    ends: AtomicBool,
    /// 0 if nobody else gets the pictures.
    kbps: AtomicU32,
    whole: AtomicBool,
}

/// A camera or a screen that is on. It goes off with this value.
#[derive(Debug)]
pub struct Taking(Arc<Wish>);

impl Drop for Taking {
    fn drop(&mut self) {
        self.0.ends.store(true, Ordering::Relaxed);
    }
}

impl Taking {
    /// Turns on the camera of this name, or any if there is none.
    pub fn camera(name: String, tell: impl Fn(Taken) + Send + 'static) -> Self {
        Self::start(tell, move |wish, tell| camera(&name, wish, tell))
    }

    /// Shows what [`Surface::id`] names.
    pub fn screen(id: String, tell: impl Fn(Taken) + Send + 'static) -> Self {
        Self::start(tell, move |wish, tell| screen(&id, wish, tell))
    }

    fn start<T: Fn(Taken) + Send + 'static>(
        tell: T,
        take: impl FnOnce(&Wish, &T) -> Result<(), VideoError> + Send + 'static,
    ) -> Self {
        let wish = Arc::new(Wish::default());
        let run = {
            let wish = wish.clone();
            move || {
                if let Err(error) = take(&wish, &tell) {
                    tell(Taken::Trouble(error));
                }
            }
        };
        if let Err(error) = thread::Builder::new().name("ferrix-pictures".into()).spawn(run) {
            tracing::error!("no thread for the pictures: {error}");
        }
        Self(wish)
    }

    /// How many kilobits a second others get; 0 for none.
    pub fn rate(&self, kbps: u32) {
        self.0.kbps.store(kbps, Ordering::Relaxed);
    }

    /// Somebody cannot show anything before the next whole picture.
    pub fn whole(&self) {
        self.0.whole.store(true, Ordering::Relaxed);
    }
}

impl Wish {
    fn ends(&self) -> bool {
        self.ends.load(Ordering::Relaxed)
    }
}

/// The largest picture of a camera for so many kilobits a second.
const fn camera_size(kbps: u32) -> (u32, u32) {
    match kbps {
        0..200 => (320, 180),
        200..500 => (640, 360),
        500..1200 => (960, 540),
        _ => (1280, 720),
    }
}

const fn screen_size(kbps: u32) -> (u32, u32) {
    if kbps < 400 { (1280, 720) } else { (1920, 1080) }
}

/// Encodes what one camera or screen gives.
struct Sender<'a, T> {
    wish: &'a Wish,
    tell: &'a T,
    screen: bool,
    start: Instant,
    encoder: Option<(Encoder, Instant)>,
    previewed: Option<Instant>,
}

impl<'a, T: Fn(Taken)> Sender<'a, T> {
    fn new(wish: &'a Wish, tell: &'a T, screen: bool) -> Self {
        Self { wish, tell, screen, start: Instant::now(), encoder: None, previewed: None }
    }

    fn new_picture(&mut self, picture: &Yuv) -> Result<(), VideoError> {
        let pause = if self.screen { Duration::from_millis(250) } else { Duration::ZERO };
        if self.previewed.is_none_or(|at| at.elapsed() >= pause) {
            self.previewed = Some(Instant::now());
            (self.tell)(Taken::Picture(picture.fit(PREVIEW.0, PREVIEW.1).to_picture()?));
        }
        self.send(picture)
    }

    fn send(&mut self, picture: &Yuv) -> Result<(), VideoError> {
        let wanted = self.wish.kbps.load(Ordering::Relaxed);
        if wanted == 0 {
            self.encoder = None;
            return Ok(());
        }
        // The encoder in use decides the size, so that it does not jump.
        let kbps = match &self.encoder {
            Some((encoder, since)) => {
                let now = encoder.kbps();
                let lower = wanted < now / 5 * 4 && since.elapsed() >= LOWER;
                let higher = wanted > now / 4 * 5 && since.elapsed() >= HIGHER;
                if lower || higher { wanted } else { now }
            }
            None => wanted,
        };
        let (width, height) = if self.screen { screen_size(kbps) } else { camera_size(kbps) };
        let picture = picture.fit(width, height);
        if self.encoder.as_ref().is_none_or(|(encoder, _)| encoder.kbps() != kbps || !encoder.fits(&picture))
        {
            let encoder = Encoder::new(picture.width, picture.height, kbps, self.screen)?;
            self.encoder = Some((encoder, Instant::now()));
        }
        let Some((encoder, _)) = &mut self.encoder else { return Ok(()) };
        let time = self.start.elapsed().as_micros() * u128::from(RATE) / 1_000_000;
        let time = u64::try_from(time).unwrap_or(0);
        let whole = self.wish.whole.swap(false, Ordering::Relaxed);
        match encoder.encode(&picture, i64::try_from(time).unwrap_or(0), whole)? {
            Some(data) => (self.tell)(Taken::Encoded { data, time }),
            // It was left out, and is still to come.
            None if whole => self.wish.whole.store(true, Ordering::Relaxed),
            None => {}
        }
        Ok(())
    }
}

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

/// The name of the camera for tests.
const PATTERN: &str = "Pattern";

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

fn camera(name: &str, wish: &Wish, tell: &impl Fn(Taken)) -> Result<(), VideoError> {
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

/// A bar that moves over colored fields.
fn pattern<T: Fn(Taken)>(wish: &Wish, sender: &mut Sender<'_, T>) -> Result<(), VideoError> {
    let (width, height) = (1280_u32, 720_u32);
    let mut step = 0;
    while !wish.ends() {
        let start = Instant::now();
        let color = |n: u32| {
            let (x, y) = (n % width, n / width);
            if x.wrapping_sub(step * 8 % width) < 40 {
                return [255; 4];
            }
            let field = x / 160 + y / 180;
            [(field * 25) as u8, (200 - field * 15) as u8, (90 + field * 10) as u8, 255]
        };
        let rgba: Vec<u8> = (0..width * height).flat_map(color).collect();
        sender.new_picture(&Yuv::from_rgba(width, height, &rgba)?)?;
        step += 1;
        thread::sleep(CAMERA_STEP.saturating_sub(start.elapsed()));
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

fn screen(id: &str, wish: &Wish, tell: &impl Fn(Taken)) -> Result<(), VideoError> {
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

/// Sends what `next` gives; `None` if nothing has changed.
fn show<T: Fn(Taken)>(
    wish: &Wish,
    sender: &mut Sender<'_, T>,
    mut next: impl FnMut(Duration) -> Result<Option<Yuv>, VideoError>,
) -> Result<(), VideoError> {
    let mut last: Option<Yuv> = None;
    let mut again = 0;
    while !wish.ends() {
        if let Some(picture) = next(SCREEN_STEP * 2)? {
            sender.new_picture(&picture)?;
            last = Some(picture);
            again = 0;
        } else if let Some(picture) = &last
            && (again < SHARPER || sender.encoder.is_none() || wish.whole.load(Ordering::Relaxed))
        {
            again += 1;
            sender.send(picture)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::channel;

    use nokhwa::utils::Resolution;

    use super::*;
    use crate::codec::is_whole;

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

    #[test]
    fn others_get_what_they_need() {
        let (tell, taken) = channel();
        let wish = Wish::default();
        let tell = move |event| {
            let _ = tell.send(event);
        };
        let mut sender = Sender::new(&wish, &tell, false);
        let picture = Yuv::from_rgba(1280, 720, &vec![90; 1280 * 720 * 4]).unwrap();
        let encoded = || {
            let data = taken.try_iter().filter_map(|event| match event {
                Taken::Encoded { data, .. } => Some(data),
                _ => None,
            });
            data.collect::<Vec<_>>()
        };
        // Only a preview at first.
        sender.new_picture(&picture).unwrap();
        assert!(encoded().is_empty());
        wish.kbps.store(300, Ordering::Relaxed);
        sender.new_picture(&picture).unwrap();
        sender.new_picture(&picture).unwrap();
        let data = encoded();
        assert!(is_whole(&data[0]) && !is_whole(&data[1]));
        // 640 pixels wide.
        assert_eq!(data[0][6..8], [0x80, 0x02]);
        // A bit more does not change it, and somebody can ask.
        wish.kbps.store(330, Ordering::Relaxed);
        wish.whole.store(true, Ordering::Relaxed);
        sender.new_picture(&picture).unwrap();
        sender.new_picture(&picture).unwrap();
        let data = encoded();
        assert!(is_whole(&data[0]) && !is_whole(&data[1]));
    }

    #[test]
    fn a_still_screen_is_sent_until_it_is_sharp() {
        let (tell, taken) = channel();
        let wish = Wish::default();
        wish.kbps.store(500, Ordering::Relaxed);
        let tell = move |event| {
            let _ = tell.send(event);
        };
        let mut sender = Sender::new(&wish, &tell, true);
        let mut steps = 0;
        show(&wish, &mut sender, |_| {
            steps += 1;
            if steps == 40 {
                wish.ends.store(true, Ordering::Relaxed);
            }
            if steps == 30 {
                wish.whole.store(true, Ordering::Relaxed);
            }
            (steps == 1).then(|| Yuv::from_rgba(640, 360, &vec![90; 640 * 360 * 4])).transpose()
        })
        .unwrap();
        let count = taken.try_iter().filter(|event| matches!(event, Taken::Encoded { .. })).count();
        assert_eq!(count, 1 + SHARPER as usize + 1);
    }
}
