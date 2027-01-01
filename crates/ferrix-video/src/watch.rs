//! Shows the pictures of somebody else.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::thread;
use std::time::{Duration, Instant};

use crate::codec::Decoder;
use crate::picture::Picture;

/// So many frames wait at most; about a second.
const QUEUE: usize = 30;

/// The time between two questions for a whole picture.
const ASK: Duration = Duration::from_millis(700);

#[derive(Debug)]
pub enum Watched {
    Picture(Picture),
    /// Nothing can be shown before the next whole picture.
    NeedWhole,
}

/// The pictures of one camera or screen. It ends with this value.
#[derive(Debug)]
pub struct Watch {
    frames: SyncSender<Vec<u8>>,
    lost: Arc<AtomicBool>,
}

impl Watch {
    pub fn start(tell: impl Fn(Watched) + Send + 'static) -> Self {
        let (frames, receiver) = sync_channel(QUEUE);
        let lost = Arc::new(AtomicBool::new(false));
        let run = {
            let lost = lost.clone();
            move || run(&receiver, &lost, &tell)
        };
        if let Err(error) = thread::Builder::new().name("ferrix-watch".into()).spawn(run) {
            tracing::error!("no thread for the pictures: {error}");
        }
        Self { frames, lost }
    }

    /// A VP8 frame. With a `gap`, something is missing before it.
    pub fn frame(&self, data: Vec<u8>, gap: bool) {
        if gap {
            self.lost.store(true, Ordering::Release);
        }
        if self.frames.try_send(data).is_err() {
            // This device is too slow. It goes on with the next whole one.
            self.lost.store(true, Ordering::Release);
        }
    }
}

fn run(frames: &Receiver<Vec<u8>>, lost: &AtomicBool, tell: &impl Fn(Watched)) {
    let mut decoder = match Decoder::new() {
        Ok(decoder) => decoder,
        Err(error) => {
            tracing::error!("no decoder: {error}");
            return;
        }
    };
    let mut asked: Option<Instant> = None;
    while let Ok(data) = frames.recv() {
        if lost.swap(false, Ordering::Acquire) {
            decoder.lost();
        }
        match decoder.decode(&data) {
            Ok(Some(picture)) => tell(Watched::Picture(picture)),
            Ok(None) => {}
            Err(error) => tracing::debug!("a picture of a call: {error}"),
        }
        if !decoder.waits() {
            asked = None;
        } else if asked.is_none_or(|at| at.elapsed() >= ASK) {
            asked = Some(Instant::now());
            tell(Watched::NeedWhole);
        }
    }
}
