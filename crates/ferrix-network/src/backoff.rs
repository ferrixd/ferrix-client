use std::time::Duration;

/// How long to wait before the next try: twice as long each time, up to a
/// limit, and spread so that not everybody comes back in the same moment after
/// a server restarts.
#[derive(Debug, Clone)]
pub struct Backoff {
    base: Duration,
    max: Duration,
    tries: u32,
}

impl Backoff {
    #[must_use]
    pub const fn new(base: Duration, max: Duration) -> Self {
        Self { base, max, tries: 0 }
    }

    /// Forgets the failures, after a connection that worked.
    pub const fn reset(&mut self) {
        self.tries = 0;
    }

    /// The next delay, between half of the current step and all of it.
    pub fn next_delay(&mut self) -> Duration {
        let mut byte = [0u8; 2];
        // Without random numbers the delay is merely less spread.
        let _ = aws_lc_rs::rand::fill(&mut byte);
        self.delay(f64::from(u16::from_le_bytes(byte)) / f64::from(u16::MAX))
    }

    fn delay(&mut self, spread: f64) -> Duration {
        let step = self.base.saturating_mul(1 << self.tries.min(16)).min(self.max);
        self.tries = self.tries.saturating_add(1);
        step.mul_f64(0.5 + spread / 2.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grows_to_the_limit_and_starts_over() {
        let mut backoff = Backoff::new(Duration::from_secs(2), Duration::from_secs(60));
        let full: Vec<u64> = (0..7).map(|_| backoff.delay(1.0).as_secs()).collect();
        assert_eq!(full, [2, 4, 8, 16, 32, 60, 60]);
        assert_eq!(backoff.delay(0.0).as_secs(), 30);
        backoff.reset();
        assert!(backoff.next_delay() <= Duration::from_secs(2));
    }
}
