//! Changes the sample rate.

use std::f64::consts::PI;

/// Zero crossings of the filter on each side.
const WIDTH: f64 = 16.0;
/// Positions between two samples that the filter knows.
const PHASES: usize = 512;

/// A windowed sinc filter for interleaved samples. It goes on where the last
/// piece has ended.
#[derive(Debug)]
pub struct Resampler {
    channels: usize,
    /// Input samples for each output sample.
    step: f64,
    /// For each phase, `taps` weights.
    table: Vec<f32>,
    taps: usize,
    input: Vec<f32>,
    /// The next output sample, in frames of `input`.
    at: f64,
    out: Vec<f32>,
}

impl Resampler {
    #[must_use]
    pub fn new(from: u32, to: u32, channels: usize) -> Self {
        let step = f64::from(from) / f64::from(to);
        let cutoff = if from == to { 1.0 } else { (1.0 / step).min(1.0) * 0.95 };
        let half = (WIDTH / cutoff).ceil();
        let taps = half as usize * 2;
        let mut table = Vec::with_capacity(taps * PHASES);
        for phase in 0..PHASES {
            let phase = phase as f64 / PHASES as f64;
            let weights = (0..taps).map(|tap| {
                let x = tap as f64 - (half - 1.0) - phase;
                let sinc = if x == 0.0 { 1.0 } else { (PI * x * cutoff).sin() / (PI * x * cutoff) };
                // Blackman
                let w = PI * x / half;
                let window = if w.abs() >= PI { 0.0 } else { 0.42 + 0.5 * w.cos() + 0.08 * (2.0 * w).cos() };
                sinc * window * cutoff
            });
            table.extend(weights.map(|w| w as f32));
        }
        // Silence before the start, so that nothing is delayed.
        let input = vec![0.0; (half as usize - 1) * channels];
        Self { channels, step, table, taps, input, at: 0.0, out: Vec::new() }
    }

    /// Adds samples and returns what can be computed by now.
    pub fn push(&mut self, samples: &[f32]) -> &[f32] {
        self.out.clear();
        if (self.step - 1.0).abs() < f64::EPSILON {
            self.out.extend_from_slice(samples);
            return &self.out;
        }
        self.input.extend_from_slice(samples);
        let frames = self.input.len() / self.channels;
        while self.at as usize + self.taps <= frames {
            let start = self.at as usize;
            let phase = ((self.at - start as f64) * PHASES as f64) as usize;
            let weights = &self.table[phase * self.taps..][..self.taps];
            for channel in 0..self.channels {
                let input = self.input[start * self.channels + channel..].iter().step_by(self.channels);
                self.out.push(input.zip(weights).map(|(s, w)| s * w).sum());
            }
            self.at += self.step;
        }
        let done = (self.at as usize).min(frames);
        self.input.drain(..done * self.channels);
        self.at -= done as f64;
        &self.out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(rate: u32, hz: f64, count: usize) -> Vec<f32> {
        (0..count).map(|n| (2.0 * PI * hz * n as f64 / f64::from(rate)).sin() as f32).collect()
    }

    #[test]
    fn keeps_a_tone() {
        for (from, to) in [(44_100, 48_000), (48_000, 44_100), (16_000, 48_000), (48_000, 16_000)] {
            let mut resampler = Resampler::new(from, to, 1);
            let input = tone(from, 1000.0, from as usize / 2);
            let out: Vec<f32> = input.chunks(333).flat_map(|part| resampler.push(part).to_vec()).collect();
            let expected = tone(to, 1000.0, to as usize / 2);
            assert!(expected.len().abs_diff(out.len()) < 200, "{from} {to}: {}", out.len());
            let worst = out.iter().zip(&expected).skip(200).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
            assert!(worst < 0.02, "{from} {to}: {worst}");
        }
    }

    #[test]
    fn takes_away_what_the_new_rate_cannot_have() {
        let mut resampler = Resampler::new(48_000, 16_000, 1);
        let out = resampler.push(&tone(48_000, 12_000.0, 48_000)).to_vec();
        assert!(out[200..].iter().all(|s| s.abs() < 0.01));
    }
}
