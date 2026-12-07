//! First-order all-pass stages for phasers and phase-shift vibratos.
//!
//! [`Allpass1`] is the topology-preserving (trapezoidal) first-order
//! all-pass `(1 − s/ωc)/(1 + s/ωc)` after the bilinear transform: unity
//! gain at every frequency, a phase falling from 0 at DC through −90° at
//! the corner to −180° at Nyquist. Its corner can move every sample
//! without zipper noise or a burst of energy (the state is the
//! integrator's, as in the analog stage), which is what a swept phaser
//! needs. A chain of `N` equal stages mixed with the dry signal notches
//! where the total phase is an odd multiple of 180°: for a corner `fc`,
//! at `fc·tan(90°·k/N)` for odd `k < N` (4 stages: 0.414·fc and 2.414·fc).
//!
//! [`warp`] gives the stage's coefficient from `f/fs` in `f32` without a
//! call to `tan`, cheap enough to sweep twelve stages per sample.

use crate::math::{cos_turns, flush_tiny, sin_turns};

/// Largest corner, as a share of the sample rate (the warp grows without
/// bound at Nyquist)
const MAX_RATIO: f32 = 0.49;

/// `tan(π·ratio)`, the bilinear transform's warped corner of `ratio = f/fs`,
/// clamped to (0, 0.49]; within 5e-6 relative of the exact value (1e-7
/// below a quarter of the sample rate)
#[inline]
pub fn warp(ratio: f32) -> f32 {
    let r = if ratio > 1e-7 { if ratio < MAX_RATIO { ratio } else { MAX_RATIO } } else { 1e-7 };
    let half = 0.5 * r;
    sin_turns(half) / cos_turns(half)
}

/// One first-order all-pass stage
#[derive(Debug, Clone, Copy, Default)]
pub struct Allpass1 {
    /// g / (1 + g)
    gain: f32,
    state: f32,
}

impl Allpass1 {
    /// A stage with its corner at `freq` Hz
    pub fn new(sample_rate: f64, freq: f64) -> Self {
        let mut a = Self::default();
        a.set_freq(sample_rate, freq);
        a
    }

    /// Corner at `freq` Hz (designed in `f64`)
    pub fn set_freq(&mut self, sample_rate: f64, freq: f64) {
        let g = super::prewarp(freq, sample_rate);
        self.gain = (g / (1.0 + g)) as f32;
    }

    /// Corner from a warped frequency `g = tan(π·f/fs)` (see [`warp`])
    #[inline]
    pub fn set_warped(&mut self, g: f32) {
        self.gain = g / (1.0 + g);
    }

    pub fn reset(&mut self) {
        self.state = 0.0;
    }

    /// All-pass output: twice the one-pole low pass, minus the input
    #[inline]
    pub fn process(&mut self, x: f32) -> f32 {
        let v = (x - self.state) * self.gain;
        let low = v + self.state;
        self.state = flush_tiny(low + v);
        2.0 * low - x
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f64 = 48_000.0;

    /// Gain and phase (radians) of `stage` at `freq`, from a steady sine
    fn response(mut stage: Allpass1, freq: f64) -> (f64, f64) {
        let w = core::f64::consts::TAU * freq / SR;
        let n = 48_000;
        let (mut re, mut im, mut power) = (0.0, 0.0, 0.0);
        for i in 0..n {
            let y = f64::from(stage.process((w * i as f64).sin() as f32));
            if i >= n / 2 {
                re += y * (w * i as f64).sin();
                im += y * (w * i as f64).cos();
                power += y * y;
            }
        }
        let half = (n / 2) as f64;
        ((2.0 * power / half).sqrt(), im.atan2(re))
    }

    #[test]
    fn unity_gain_and_quarter_turn_at_the_corner() {
        for fc in [100.0, 1000.0, 8000.0] {
            let (gain, phase) = response(Allpass1::new(SR, fc), fc);
            assert!((gain - 1.0).abs() < 1e-3, "gain {gain} at {fc}");
            assert!((phase + core::f64::consts::FRAC_PI_2).abs() < 2e-3, "phase {phase} at {fc}");
        }
        for f in [50.0, 3000.0, 15_000.0] {
            let (gain, _) = response(Allpass1::new(SR, 1000.0), f);
            assert!((gain - 1.0).abs() < 1e-3, "gain {gain} at {f}");
        }
    }

    #[test]
    fn warp_matches_tan() {
        for i in 1..490 {
            let ratio = i as f32 * 0.001;
            let exact = (core::f64::consts::PI * f64::from(ratio)).tan();
            let err = (f64::from(warp(ratio)) / exact - 1.0).abs();
            assert!(err < if ratio < 0.25 { 2e-7 } else { 5e-6 }, "ratio {ratio}: relative error {err}");
        }
        assert!(warp(0.0) > 0.0 && warp(f32::NAN) > 0.0 && warp(2.0).is_finite());
    }

    #[test]
    fn warped_and_designed_corners_agree() {
        let mut a = Allpass1::new(SR, 1234.0);
        let mut b = Allpass1::default();
        b.set_warped(warp((1234.0 / SR) as f32));
        let mut worst = 0.0f32;
        for i in 0..4800 {
            let x = ((i * 7919) % 101) as f32 / 50.0 - 1.0;
            worst = worst.max((a.process(x) - b.process(x)).abs());
        }
        assert!(worst < 1e-5, "{worst}");
    }
}
