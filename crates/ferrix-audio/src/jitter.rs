//! Puts the sound of somebody else back into an even flow.

use std::collections::{BTreeMap, VecDeque};
use std::time::Instant;

use opus::{Channels, Decoder};

use crate::{AudioError, RATE};

/// 20 milliseconds, as everybody sends it.
const FRAME: u64 = 960;
/// Two channels of the longest Opus packet, 120 milliseconds.
const LONGEST: usize = 5760 * 2;
/// How much is held back at least and at most.
const LEAST: u64 = 2 * FRAME;
const MOST: u64 = 20 * FRAME;
/// So many packets in a row are made up before there is silence.
const MADE_UP: u32 = 3;
/// A larger hole is a pause.
const PAUSE: u64 = 6 * FRAME;
/// Packets that wait, at most; two seconds.
const WAITING: usize = 100;

/// Somebody else in a call.
pub(crate) struct Voice {
    decoder: Decoder,
    /// Packets by their time, in samples with [`RATE`].
    packets: BTreeMap<u64, (Vec<u8>, Instant)>,
    /// When the next packet belongs; `None` in a pause.
    next: Option<u64>,
    sound: VecDeque<f32>,
    start: Instant,
    /// The shortest way through the network, compared to the time of the
    /// packets, and how much longer it takes at times.
    way: Option<f64>,
    late: f64,
    made_up: u32,
    since_drop: u32,
    scratch: Vec<f32>,
}

impl Voice {
    pub(crate) fn new(now: Instant) -> Result<Self, AudioError> {
        Ok(Self {
            decoder: Decoder::new(RATE, Channels::Stereo)?,
            packets: BTreeMap::new(),
            next: None,
            sound: VecDeque::new(),
            start: now,
            way: None,
            late: 0.0,
            made_up: 0,
            since_drop: 0,
            scratch: vec![0.0; LONGEST],
        })
    }

    /// How much is held back right now.
    fn target(&self) -> u64 {
        (self.late as u64 + FRAME).clamp(LEAST, MOST)
    }

    pub(crate) fn push(&mut self, time: u64, packet: Vec<u8>, now: Instant) {
        let way = now.saturating_duration_since(self.start).as_secs_f64() * f64::from(RATE) - time as f64;
        match &mut self.way {
            // (The clocks of two devices never agree: it goes up slowly.)
            Some(shortest) if (way - *shortest).abs() < f64::from(2 * RATE) => {
                *shortest = (*shortest + 0.5).min(way);
                self.late = (way - *shortest).max(self.late * 0.995);
            }
            _ => {
                // The first one, or the sender started anew.
                self.way = Some(way);
                self.late = 0.0;
                self.packets.clear();
                self.next = None;
            }
        }
        if self.next.is_some_and(|next| time < next) {
            return;
        }
        self.packets.insert(time, (packet, now));
        if self.packets.len() > WAITING {
            self.packets.pop_first();
        }
    }

    fn decode(&mut self, packet: &[u8], lost: bool) -> usize {
        let room = if packet.is_empty() || lost { FRAME as usize * 2 } else { LONGEST };
        let count = self.decoder.decode_float(packet, &mut self.scratch[..room], lost).unwrap_or(0);
        self.sound.extend(&self.scratch[..count * 2]);
        count
    }

    /// Decodes the next packet, or makes one up. Returns whether there is
    /// anything.
    fn fill(&mut self, now: Instant) -> bool {
        let Some(next) = self.next else {
            // Starts once enough is there to go on without a break.
            let Some((&first, (_, arrived))) = self.packets.first_key_value() else { return false };
            let waited = now.saturating_duration_since(*arrived).as_secs_f64() * f64::from(RATE);
            if (waited as u64) < self.target() {
                return false;
            }
            self.next = Some(first);
            self.made_up = 0;
            return true;
        };
        if let Some((packet, _)) = self.packets.remove(&next) {
            let before = self.sound.len();
            let count = self.decode(&packet, false).max(1);
            self.next = Some(next + count as u64);
            self.made_up = 0;
            self.hurry(next, before);
            return true;
        }
        let later = self.packets.first_key_value().map(|(&time, _)| time);
        if later.is_some_and(|time| time - next > PAUSE) || (later.is_none() && self.made_up >= MADE_UP) {
            self.next = None;
            return true;
        }
        self.made_up += 1;
        // The next packet may hold a copy of this one in low quality.
        let copy = later.filter(|time| time - next == FRAME).and_then(|time| self.packets.get(&time));
        let copy = copy.map(|(packet, _)| packet.clone());
        match copy {
            Some(packet) => self.decode(&packet, true),
            None => self.decode(&[], false),
        };
        self.next = Some(next + FRAME);
        true
    }

    /// Leaves something out if too much is held back: preferably a pause.
    fn hurry(&mut self, next: u64, before: usize) {
        self.since_drop += 1;
        let Some((&last, _)) = self.packets.last_key_value() else { return };
        let spare = (last - next).saturating_sub(self.target());
        if spare < 3 * FRAME || self.since_drop < 5 {
            return;
        }
        let quiet = self.sound.iter().skip(before).all(|sample| sample.abs() < 0.01);
        if quiet || spare > 10 * FRAME {
            self.sound.truncate(before);
            self.since_drop = 0;
        }
    }

    /// Adds the next samples to `out`, two channels, as loud as wanted.
    /// Returns how loud they were.
    pub(crate) fn mix(&mut self, out: &mut [f32], volume: f32, now: Instant) -> f32 {
        while self.sound.len() < out.len() {
            if !self.fill(now) {
                break;
            }
        }
        let mut sum = 0.0;
        let count = self.sound.len().min(out.len());
        for (out, sample) in out.iter_mut().zip(self.sound.drain(..count)) {
            *out += sample * volume;
            sum += sample * sample;
        }
        (sum / out.len().max(1) as f32).sqrt()
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use opus::{Application, Encoder};

    use super::*;

    fn packets(count: usize) -> Vec<Vec<u8>> {
        let mut encoder = Encoder::new(RATE, Channels::Mono, Application::Voip).unwrap();
        (0..count)
            .map(|frame| {
                let tone = (0..960).map(|n| ((frame * 960 + n) as f32 * 0.05).sin() * 0.4);
                encoder.encode_vec_float(&tone.collect::<Vec<_>>(), 1500).unwrap()
            })
            .collect()
    }

    /// Plays packets that arrive at these milliseconds. Returns the loudness
    /// of each 10 milliseconds.
    fn play(arrivals: &[(u64, usize)], packets: &[Vec<u8>], until: u64) -> Vec<f32> {
        let start = Instant::now();
        let mut voice = Voice::new(start).unwrap();
        let mut levels = Vec::new();
        for ms in (0..until).step_by(10) {
            let now = start + Duration::from_millis(ms);
            for (_, index) in arrivals.iter().filter(|(at, _)| (ms..ms + 10).contains(at)) {
                voice.push(1_000_000 + *index as u64 * 960, packets[*index].clone(), now);
            }
            let mut out = [0.0; 960];
            levels.push(voice.mix(&mut out, 1.0, now));
        }
        levels
    }

    fn silent(levels: &[f32]) -> usize {
        levels.iter().filter(|level| **level < 0.05).count()
    }

    #[test]
    fn an_even_flow_has_no_holes() {
        let packets = packets(100);
        let arrivals: Vec<_> = (0..100).map(|n| (n as u64 * 20, n)).collect();
        let levels = play(&arrivals, &packets, 1900);
        assert!(silent(&levels[8..]) == 0, "{levels:?}");
    }

    #[test]
    fn uneven_packets_are_smoothed_after_a_while() {
        let packets = packets(300);
        // Every fifth packet comes 70 ms late, and some come in the wrong order.
        let arrivals: Vec<_> =
            (0..300).map(|n| (n as u64 * 20 + if n % 5 == 0 { 70 } else { 0 }, n)).collect();
        let levels = play(&arrivals, &packets, 5900);
        assert_eq!(silent(&levels[200..]), 0);
    }

    #[test]
    fn lost_packets_are_made_up() {
        let packets = packets(100);
        let arrivals: Vec<_> = (0..100).filter(|n| n % 10 != 5).map(|n| (n as u64 * 20, n)).collect();
        let levels = play(&arrivals, &packets, 1900);
        assert_eq!(silent(&levels[10..]), 0, "{levels:?}");
    }

    #[test]
    fn nothing_is_held_back_for_good() {
        let packets = packets(400);
        // The network stands still for half a second once.
        let arrivals: Vec<_> =
            (0..400).map(|n| (if (50..75).contains(&n) { 1500 } else { n as u64 * 20 }, n)).collect();
        let start = Instant::now();
        let mut voice = Voice::new(start).unwrap();
        let mut held = 0;
        for ms in (0..8000).step_by(10) {
            let now = start + Duration::from_millis(ms);
            for (_, index) in arrivals.iter().filter(|(at, _)| (ms..ms + 10).contains(at)) {
                voice.push(*index as u64 * 960, packets[*index].clone(), now);
            }
            voice.mix(&mut [0.0; 960], 1.0, now);
            held = voice.packets.len();
        }
        assert!(held < 20, "{held}");
    }

    #[test]
    fn a_pause_is_silent_and_ends() {
        let packets = packets(100);
        let arrivals: Vec<_> =
            (0..100).filter(|n| !(30..70).contains(n)).map(|n| (n as u64 * 20, n)).collect();
        let levels = play(&arrivals, &packets, 2000);
        assert!(silent(&levels[75..140]) > 60);
        assert_eq!(silent(&levels[150..195]), 0, "{levels:?}");
    }
}
