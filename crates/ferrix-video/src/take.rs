//! Takes pictures: from a camera, or from the screen.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use crate::VideoError;
use crate::codec::{Encoder, RATE};
use crate::picture::{Picture, Yuv};

#[cfg(not(any(target_os = "freebsd", target_os = "android", target_os = "ios")))]
#[path = "take/system.rs"]
mod system;
#[cfg(target_os = "android")]
#[path = "take/android.rs"]
mod system;
#[cfg(any(target_os = "freebsd", target_os = "ios"))]
#[path = "take/none.rs"]
mod system;

pub use system::{cameras, surfaces};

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
        Self::start(tell, move |wish, tell| system::camera(&name, wish, tell))
    }

    /// Shows what [`Surface::id`] names.
    pub fn screen(id: String, tell: impl Fn(Taken) + Send + 'static) -> Self {
        Self::start(tell, move |wish, tell| system::screen(&id, wish, tell))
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

/// The name of the camera for tests.
const PATTERN: &str = "Pattern";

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

    use super::*;
    use crate::codec::is_whole;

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
