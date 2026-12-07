//! A resonant filter swept every sample: wahs, envelope filters.
//!
//! [`SweptSvf`] is the state variable filter of [`super::svf`] with its
//! coefficients given directly as the warped frequency `g = tan(π·f/fs)`
//! ([`warp`], in `f32` without a call to `tan`) and the damping `k = 1/Q`,
//! computed by the caller for each sample instead of designed in `f64`:
//! a wah's centre and Q move with the pedal, an envelope filter's with
//! the playing. The state is the two integrators', as in the analog
//! circuit, so moving `g` and `k` does not inject energy: the filter
//! stays bounded at the highest Q swept at audio rate (tested), where a
//! direct-form biquad would zipper or blow up.
//!
//! The three outputs are those of [`Bands`]: `low` has a DC gain of 1
//! and a peak of about Q at the centre, `band` a peak of Q (`k·band` is
//! the band pass with 0 dB at the centre), `high` a gain of 1 at
//! Nyquist. They sum back to the input: `low + k·band + high = x`.

pub use super::allpass::warp;
use super::svf::Bands;
use crate::math::flush_tiny;

/// Highest Q the filter accepts (`k` is clamped to its inverse)
pub const MAX_Q: f32 = 50.0;
/// Lowest Q the filter accepts
pub const MIN_Q: f32 = 0.05;

/// State variable filter with per-sample `g` and `k`
#[derive(Debug, Clone, Copy, Default)]
pub struct SweptSvf {
    ic1: f32,
    ic2: f32,
}

impl SweptSvf {
    pub fn reset(&mut self) {
        self.ic1 = 0.0;
        self.ic2 = 0.0;
    }

    /// Filter one sample with warped frequency `g` (from [`warp`]) and
    /// damping `k = 1/Q`; both are clamped to the filter's range
    #[inline]
    pub fn process(&mut self, v0: f32, g: f32, k: f32) -> Bands {
        let g = if g > 1e-7 { g } else { 1e-7 };
        let k = if k > 1.0 / MAX_Q { if k < 1.0 / MIN_Q { k } else { 1.0 / MIN_Q } } else { 1.0 / MAX_Q };
        let a1 = 1.0 / (1.0 + g * (g + k));
        let a2 = g * a1;
        let a3 = g * a2;
        let v3 = v0 - self.ic2;
        let v1 = a1 * self.ic1 + a2 * v3;
        let v2 = self.ic2 + a2 * self.ic1 + a3 * v3;
        self.ic1 = flush_tiny(2.0 * v1 - self.ic1);
        self.ic2 = flush_tiny(2.0 * v2 - self.ic2);
        Bands { low: v2, band: v1, high: v0 - k * v1 - v2 }
    }
}

#[cfg(test)]
mod tests {
    use super::super::Shape;
    use super::super::svf::{Svf, SvfCoeffs};
    use super::*;

    const FS: f64 = 48_000.0;

    /// With steady coefficients it is the designed SVF
    #[test]
    fn matches_the_designed_svf() {
        for (freq, q) in [(350.0, 8.0), (1200.0, 0.707), (6000.0, 20.0)] {
            let mut designed = Svf::new(SvfCoeffs::new(Shape::Bandpass, FS, freq, q, 0.0));
            let mut swept = SweptSvf::default();
            let (g, k) = (warp((freq / FS) as f32), 1.0 / q as f32);
            let mut worst = 0.0f32;
            for n in 0..8192 {
                let x = if n == 0 { 1.0 } else { ((n * 7919) % 101) as f32 / 500.0 - 0.1 };
                let b = swept.process(x, g, k);
                worst = worst.max((designed.process(x) - k * b.band).abs());
                assert!((b.low + k * b.band + b.high - x).abs() < 1e-5);
            }
            assert!(worst < 1e-5, "{freq} Hz, Q {q}: {worst}");
        }
    }

    /// The highest Q swept over the whole range at audio rate, fed a
    /// full-scale square: the output stays below the Q a steady tone at
    /// the centre would reach
    #[test]
    fn stays_bounded_at_the_highest_q_under_audio_rate_sweeps() {
        for rate in [5.0f64, 200.0, 2000.0] {
            let mut f = SweptSvf::default();
            let mut peak = 0.0f32;
            for n in 0..96_000 {
                let t = n as f64 / FS;
                let freq = 60.0 * 300f64.powf(0.5 + 0.5 * (std::f64::consts::TAU * rate * t).sin());
                let g = warp((freq / FS) as f32);
                let x = if (n / 41) % 2 == 0 { 1.0 } else { -1.0 };
                let b = f.process(x, g, 1.0 / MAX_Q);
                peak = peak.max(b.low.abs()).max(b.band.abs()).max(b.high.abs());
            }
            println!("sweep at {rate} Hz: peak {peak:.1}");
            assert!(peak.is_finite() && peak < MAX_Q, "sweep at {rate} Hz: {peak}");
        }
    }

    #[test]
    fn clamps_out_of_range_coefficients() {
        let mut f = SweptSvf::default();
        for n in 0..1000 {
            let b = f.process(if n % 2 == 0 { 1.0 } else { -1.0 }, f32::MAX, 0.0);
            assert!(b.low.is_finite() && b.band.is_finite() && b.high.is_finite());
            let b = f.process(1.0, -1.0, -5.0);
            assert!(b.low.is_finite() && b.band.is_finite());
        }
    }
}
