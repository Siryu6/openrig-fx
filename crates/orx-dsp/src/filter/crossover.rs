//! Two-way band splitting.
//!
//! [`Crossover`] is the fourth-order Linkwitz-Riley crossover: each band is
//! two Butterworth sections in series (low passes for the low band, high
//! passes for the high one), so both bands are 6 dB down at the split and
//! their sum is an all-pass: flat in magnitude at every frequency, the
//! input with a phase turning through −360° around the split. The bilinear
//! transform keeps that identity, so the bands of a digital crossover sum
//! back as flat as the analog ones. The first sections of both bands are
//! the low and high outputs of one state variable filter.

use super::Shape;
use super::svf::{Svf, SvfCoeffs};
use core::f64::consts::FRAC_1_SQRT_2;

/// Fourth-order Linkwitz-Riley crossover (24 dB/octave per band)
#[derive(Debug, Clone, Copy)]
pub struct Crossover {
    /// Butterworth section giving the first low and high pass
    first: Svf,
    second_low: Svf,
    second_high: Svf,
}

impl Crossover {
    /// A crossover splitting at `freq` Hz
    pub fn new(sample_rate: f64, freq: f64) -> Self {
        let lp = SvfCoeffs::lowpass(sample_rate, freq);
        let hp = SvfCoeffs::new(Shape::Highpass, sample_rate, freq, FRAC_1_SQRT_2, 0.0);
        Self { first: Svf::new(lp), second_low: Svf::new(lp), second_high: Svf::new(hp) }
    }

    pub fn reset(&mut self) {
        self.first.reset();
        self.second_low.reset();
        self.second_high.reset();
    }

    /// The low and the high band of one input sample
    #[inline]
    pub fn process(&mut self, x: f32) -> (f32, f32) {
        let b = self.first.bands(x);
        (self.second_low.process(b.low), self.second_high.process(b.high))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FS: f64 = 48_000.0;

    /// Gain of `h` at `freq`, by a direct DFT
    fn gain(h: &[f32], freq: f64) -> f64 {
        let w = core::f64::consts::TAU * freq / FS;
        let (mut re, mut im) = (0.0, 0.0);
        for (n, x) in h.iter().enumerate() {
            re += f64::from(*x) * (w * n as f64).cos();
            im -= f64::from(*x) * (w * n as f64).sin();
        }
        re.hypot(im)
    }

    fn responses(freq: f64) -> (Vec<f32>, Vec<f32>) {
        let mut x = Crossover::new(FS, freq);
        (0..1 << 14).map(|n| x.process(if n == 0 { 1.0 } else { 0.0 })).unzip()
    }

    #[test]
    fn bands_sum_flat() {
        for split in [200.0, 800.0, 3000.0] {
            let (low, high) = responses(split);
            let sum: Vec<f32> = low.iter().zip(&high).map(|(a, b)| a + b).collect();
            let mut worst = 0.0f64;
            for k in 1..200 {
                let f = 20.0 * 1000f64.powf(f64::from(k) / 200.0);
                worst = worst.max((20.0 * gain(&sum, f).log10()).abs());
            }
            assert!(worst < 0.01, "split {split} Hz: sum off by {worst} dB");
        }
    }

    #[test]
    fn both_bands_are_6_db_down_at_the_split_and_fall_at_24_db() {
        let (low, high) = responses(800.0);
        for h in [&low, &high] {
            let db = 20.0 * gain(h, 800.0).log10();
            assert!((db + 6.02).abs() < 0.05, "{db} dB at the split");
        }
        // Two octaves away: about 24 dB per octave
        let low_far = 20.0 * gain(&low, 3200.0).log10();
        let high_far = 20.0 * gain(&high, 200.0).log10();
        assert!(low_far < -45.0 && high_far < -45.0, "{low_far} dB, {high_far} dB");
    }
}
