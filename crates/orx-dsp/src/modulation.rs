//! Pieces of modulation effects that are not oscillators (see
//! [`crate::lfo`]) or filters (see [`crate::filter`]).
//!
//! [`Lag`] is a one-pole follower with separate rise and fall times: the
//! light of a lamp that heats faster than it cools, a photocell that
//! reacts faster to light than to darkness. Driven by an LFO it skews
//! the waveform the way an opto circuit does.

/// Coefficient of a one-pole follower `y += a·(x − y)` reaching 1 − 1/e
/// of a step after `ms`
#[inline]
pub fn pole(ms: f64, sample_rate: f64) -> f32 {
    (1.0 - (-1000.0 / (ms * sample_rate)).exp()) as f32
}

/// One-pole follower with separate rise and fall times
#[derive(Debug, Clone, Copy)]
pub struct Lag {
    rise: f32,
    fall: f32,
    value: f32,
}

impl Lag {
    /// A follower at `value`, rising toward a higher target in about
    /// `rise_ms` and falling in about `fall_ms`
    pub fn new(rise_ms: f64, fall_ms: f64, sample_rate: f64, value: f32) -> Self {
        Self { rise: pole(rise_ms, sample_rate), fall: pole(fall_ms, sample_rate), value }
    }

    /// Jump to `value`
    pub fn reset(&mut self, value: f32) {
        self.value = value;
    }

    #[inline]
    pub fn value(&self) -> f32 {
        self.value
    }

    /// Move toward `target` by one sample, and return the new value
    #[inline]
    pub fn process(&mut self, target: f32) -> f32 {
        let a = if target > self.value { self.rise } else { self.fall };
        self.value += a * (target - self.value);
        self.value
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rises_and_falls_at_their_own_pace() {
        let sr = 48_000.0;
        let mut lag = Lag::new(4.0, 40.0, sr, 0.0);
        // After the rise time: 1 − 1/e of the step
        for _ in 0..192 {
            lag.process(1.0);
        }
        assert!((lag.value() - (1.0 - (-1.0f32).exp())).abs() < 2e-3, "{}", lag.value());
        lag.reset(1.0);
        for _ in 0..1920 {
            lag.process(0.0);
        }
        assert!((lag.value() - (-1.0f32).exp()).abs() < 2e-3, "{}", lag.value());
    }
}
