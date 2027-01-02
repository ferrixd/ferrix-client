//! The tones of a call that has not begun yet.

use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::Duration;

use crate::device::Output;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ringing {
    /// Somebody calls.
    Here,
    /// It rings at the other side.
    There,
}

/// A tone that repeats. It ends with this value.
#[derive(Debug)]
pub struct Tone {
    _ends: Sender<()>,
}

impl Tone {
    /// Plays through the loudspeakers of this name, or those of the system.
    #[must_use]
    pub fn start(what: Ringing, speaker: String) -> Self {
        let (ends, ended) = channel::<()>();
        let run = move || {
            let mut output = match Output::open(&speaker) {
                Ok(output) => output,
                Err(error) => {
                    tracing::warn!("no tone: {error}");
                    return;
                }
            };
            let rate = output.rate();
            let mut frame = 0_u64;
            loop {
                while output.lead() < Duration::from_millis(100) {
                    let samples: Vec<f32> = (0..u64::from(rate / 50))
                        .flat_map(|n| [sample(what, (frame + n) as f64 / f64::from(rate)); 2])
                        .collect();
                    frame += u64::from(rate / 50);
                    output.write(&samples);
                }
                if ended.recv_timeout(Duration::from_millis(20)) != Err(RecvTimeoutError::Timeout)
                    || output.failed()
                {
                    return;
                }
            }
        };
        if let Err(error) = thread::Builder::new().name("ferrix-tone".into()).spawn(run) {
            tracing::error!("no thread for the tone: {error}");
        }
        Self { _ends: ends }
    }
}

/// Plays the short tone of a notification.
pub fn chime(speaker: String) {
    let run = move || {
        let mut output = match Output::open(&speaker) {
            Ok(output) => output,
            Err(error) => {
                tracing::info!("no tone: {error}");
                return;
            }
        };
        let rate = output.rate();
        let samples: Vec<f32> = (0..rate * 7 / 10)
            .flat_map(|n| [strikes(&[(0.0, 784.0), (0.12, 1046.5)], f64::from(n) / f64::from(rate), 9.0); 2])
            .map(|sample| (sample * 0.12) as f32)
            .collect();
        let mut parts = samples.chunks(rate as usize / 25).peekable();
        // The device plays only as long as it is there, and may never begin.
        let ends = std::time::Instant::now() + Duration::from_secs(3);
        while (parts.peek().is_some() || output.lead() > Duration::ZERO)
            && !output.failed()
            && std::time::Instant::now() < ends
        {
            while output.lead() < Duration::from_millis(100)
                && let Some(part) = parts.next()
            {
                output.write(part);
            }
            thread::sleep(Duration::from_millis(10));
        }
    };
    if let Err(error) = thread::Builder::new().name("ferrix-chime".into()).spawn(run) {
        tracing::error!("no thread for the tone: {error}");
    }
}

fn wave(pitch: f64, at: f64) -> f64 {
    (at * pitch * std::f64::consts::TAU).sin()
}

/// Small bells, each struck at a time with a pitch, and how they sound then.
fn strikes(notes: &[(f64, f64)], at: f64, fades: f64) -> f64 {
    let ring = |(start, pitch): &(f64, f64)| {
        let since = at - start;
        if since < 0.0 {
            return 0.0;
        }
        let strike = (since / 0.005).min(1.0) * (-since * fades).exp();
        (wave(*pitch, since) + 0.3 * wave(pitch * 2.0, since)) * strike
    };
    notes.iter().map(ring).sum()
}

/// What the tone is at this time, in seconds.
fn sample(what: Ringing, time: f64) -> f32 {
    let sound = match what {
        // Like a small bell, twice.
        Ringing::Here => {
            let notes = [(0.0, 659.3), (0.18, 880.0), (0.6, 659.3), (0.78, 880.0)];
            strikes(&notes, time % 3.0, 5.0) * 0.16
        }
        Ringing::There => {
            let at = time % 5.0;
            let edge = (at / 0.02).min((1.0 - at) / 0.02).clamp(0.0, 1.0);
            wave(425.0, at) * edge * 0.08
        }
    };
    sound as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tones_have_pauses_and_are_not_loud() {
        for what in [Ringing::Here, Ringing::There] {
            let samples: Vec<f32> = (0..48_000 * 6).map(|n| sample(what, f64::from(n) / 48_000.0)).collect();
            let loudest = samples.iter().fold(0.0_f32, |loudest, it| loudest.max(it.abs()));
            assert!((0.05..0.5).contains(&loudest), "{loudest}");
            let pause = &samples[48_000 * 28 / 10..48_000 * 29 / 10];
            assert!(pause.iter().all(|it| it.abs() < 0.001));
        }
    }
}
