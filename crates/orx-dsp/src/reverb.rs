//! Building blocks of feedback reverberators: all-passes and delays with
//! a loss, the absorbent shelves of a loop, the decay arithmetic, mixing
//! matrices and the pedal mix law.
//!
//! The decay of a loop is set as a reverberation time `T60`: every delay
//! element of the loop, the all-passes' own included, gets the gain
//! `10^(−3·L/(fs·T60))` for its length `L` ([`loop_gain`]). That is the
//! substitution `z⁻¹ → λ·z⁻¹` over the whole loop, which scales the radius
//! of every pole by the same `λ`: every mode falls by 60 dB in `T60`,
//! whatever its frequency or the sample rate. The lows and the highs get
//! their own reverberation time from an [`Absorbent`] filter per loop
//! (Jot's method): its shelves hold the gain that turns the mid-band loss
//! of the loop into the band's ([`band_gain`]).

use crate::delay::DelayLine;
use crate::filter::Shape;
use crate::filter::svf::{Svf, SvfCoeffs};

/// What a reverb writes into its loop below this level counts as silence
/// (−100 dBFS)
pub const SILENCE: f32 = 1e-5;

/// Gain of `len` samples of a loop whose reverberation time is `t60`
/// seconds
#[inline]
pub fn loop_gain(len: f64, sample_rate: f64, t60: f64) -> f64 {
    10f64.powf(-3.0 * len / (sample_rate * t60))
}

/// Gain of a band whose reverberation time is `multiple` times `t60`,
/// relative to the mid band's, over a loop of `len` samples
#[inline]
pub fn band_gain(len: f64, sample_rate: f64, t60: f64, multiple: f64) -> f32 {
    10f64.powf(-3.0 * len / (sample_rate * t60) * (1.0 / multiple - 1.0)) as f32
}

/// Dry and wet gains for a mix of `m` (0 to 1), the law of reverb and
/// delay pedals: the dry signal stays at unity up to the middle, where the
/// reverb reaches unity; above, the dry signal falls
#[inline]
pub fn mix_gains(m: f32) -> (f32, f32) {
    ((2.0 * (1.0 - m)).min(1.0), (2.0 * m).min(1.0))
}

/// What sets a decay curve: mid RT60 (s), the low and high RT60 as
/// multiples of it, the crossovers (Hz)
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DecayBands {
    pub seconds: f64,
    pub low: f64,
    pub high: f64,
    pub crossover_low: f64,
    pub crossover_high: f64,
}

/// A Schroeder all-pass of `len` samples: `(−g + z⁻ᴸ) / (1 − g·z⁻ᴸ)`,
/// its delay attenuated by a loss
pub struct Allpass {
    line: DelayLine,
    len: usize,
}

impl Allpass {
    /// An all-pass of `len` samples (at least 1), with `extra` samples of
    /// room for a modulated read
    pub fn new(len: usize, extra: usize) -> Self {
        let len = len.max(1);
        Self { line: DelayLine::new(len + extra + 4), len }
    }

    /// Its length, samples
    pub fn len(&self) -> usize {
        self.len
    }

    /// Never empty: at least one sample
    pub fn is_empty(&self) -> bool {
        false
    }

    pub fn reset(&mut self) {
        self.line.reset();
    }

    /// Its delay line, for output taps
    pub fn line(&self) -> &DelayLine {
        &self.line
    }

    /// `x` through the all-pass of gain `g`, its delay attenuated by `loss`
    #[inline]
    pub fn process(&mut self, x: f32, g: f32, loss: f32) -> f32 {
        // Read before the write: `read(len − 1)` is `len` samples ago
        self.process_delayed(x, g, self.line.read(self.len - 1) * loss)
    }

    /// With the delay moved by `offset` samples (cubic interpolation)
    #[inline]
    pub fn process_modulated(&mut self, x: f32, g: f32, loss: f32, offset: f32) -> f32 {
        let d = self.line.read_hermite((self.len - 1) as f32 + offset);
        self.process_delayed(x, g, d * loss)
    }

    #[inline]
    fn process_delayed(&mut self, x: f32, g: f32, delayed: f32) -> f32 {
        let w = x + g * delayed;
        self.line.write(w);
        delayed - g * w
    }
}

/// A plain delay of `len` samples
pub struct Delay {
    line: DelayLine,
    len: usize,
}

impl Delay {
    /// A delay of `len` samples (at least 1)
    pub fn new(len: usize) -> Self {
        let len = len.max(1);
        Self { line: DelayLine::new(len + 4), len }
    }

    /// Its length, samples
    pub fn len(&self) -> usize {
        self.len
    }

    /// Never empty: at least one sample
    pub fn is_empty(&self) -> bool {
        false
    }

    pub fn reset(&mut self) {
        self.line.reset();
    }

    /// Its delay line, for output taps
    pub fn line(&self) -> &DelayLine {
        &self.line
    }

    /// The output of this sample, before [`Delay::write`]
    #[inline]
    pub fn output(&self) -> f32 {
        self.line.read(self.len - 1)
    }

    /// The input of this sample
    #[inline]
    pub fn write(&mut self, x: f32) {
        self.line.write(x);
    }
}

/// The frequency-dependent part of a loop's loss: a low shelf and a high
/// shelf, second order (Butterworth, no bump), each centred on its
/// crossover (half its gain, in dB, there). Second order keeps the
/// transitions within about an octave and a half, so a large ratio
/// between the bands does not reach into the mids.
#[derive(Clone, Copy)]
pub struct Absorbent {
    low: Svf,
    high: Svf,
}

impl Absorbent {
    /// A flat filter (both shelves at 0 dB)
    pub fn new(sample_rate: f64) -> Self {
        let flat = SvfCoeffs::new(Shape::HighShelf, sample_rate, 1000.0, core::f64::consts::FRAC_1_SQRT_2, 0.0);
        Self { low: Svf::new(flat), high: Svf::new(flat) }
    }

    pub fn reset(&mut self) {
        self.low.reset();
        self.high.reset();
    }

    /// Shelves of gains `low` and `high` (linear) at the crossovers
    pub fn set(&mut self, sample_rate: f64, crossover_low: f64, crossover_high: f64, low: f32, high: f32) {
        let q = core::f64::consts::FRAC_1_SQRT_2;
        let db = |gain: f32| 20.0 * f64::from(gain).log10();
        self.low.set(SvfCoeffs::new(Shape::LowShelf, sample_rate, crossover_low, q, db(low)));
        self.high.set(SvfCoeffs::new(Shape::HighShelf, sample_rate, crossover_high, q, db(high)));
    }

    /// Shelves for `bands` on a loop of `len` samples
    pub fn set_bands(&mut self, sample_rate: f64, bands: &DecayBands, len: f64) {
        let low = band_gain(len, sample_rate, bands.seconds, bands.low);
        let high = band_gain(len, sample_rate, bands.seconds, bands.high);
        self.set(sample_rate, bands.crossover_low, bands.crossover_high, low, high);
    }

    /// `x` through the shelves, crossfaded to `x` itself by `hold`
    #[inline]
    pub fn process(&mut self, x: f32, hold: f32) -> f32 {
        let y = self.high.process(self.low.process(x));
        y + (x - y) * hold
    }
}

/// `x` times the 8 × 8 Hadamard matrix scaled to be orthogonal (fast
/// transform: 24 additions)
#[inline]
pub fn hadamard8(x: &mut [f32; 8]) {
    let mut h = 1;
    while h < 8 {
        let mut i = 0;
        while i < 8 {
            for j in i..i + h {
                let (a, b) = (x[j], x[j + h]);
                x[j] = a + b;
                x[j + h] = a - b;
            }
            i += 2 * h;
        }
        h *= 2;
    }
    let scale = 1.0 / 8f32.sqrt();
    for v in x.iter_mut() {
        *v *= scale;
    }
}

/// `x` times the 8 × 8 Householder reflection `I − (2/8)·1·1ᵀ`, an
/// orthogonal mixing matrix where every line feeds every other equally
#[inline]
pub fn householder8(x: &mut [f32; 8]) {
    let sum: f32 = x.iter().sum::<f32>() * (2.0 / 8.0);
    for v in x.iter_mut() {
        *v -= sum;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn norm(x: &[f32; 8]) -> f32 {
        x.iter().map(|v| v * v).sum::<f32>().sqrt()
    }

    #[test]
    fn mixing_matrices_keep_the_energy() {
        let x = [0.3, -1.2, 0.7, 0.05, 2.0, -0.4, 0.9, -1.1];
        for mix in [hadamard8 as fn(&mut [f32; 8]), householder8] {
            let mut y = x;
            mix(&mut y);
            assert!((norm(&y) - norm(&x)).abs() < 1e-5);
            // Applied twice, both are the identity
            mix(&mut y);
            for (a, b) in y.iter().zip(&x) {
                assert!((a - b).abs() < 1e-5);
            }
        }
    }

    #[test]
    fn an_impulse_spreads_over_every_line() {
        let mut x = [0.0; 8];
        x[3] = 1.0;
        hadamard8(&mut x);
        assert!(x.iter().all(|v| (v.abs() - 1.0 / 8f32.sqrt()).abs() < 1e-6));
    }

    #[test]
    fn gains_compose_to_the_reverberation_time() {
        let (sr, t60) = (48_000.0, 2.0);
        // One second of loop falls 30 dB at a 2 s RT60
        let g = loop_gain(sr, sr, t60);
        assert!((20.0 * g.log10() + 30.0).abs() < 1e-9);
        // A band at twice the time over the same second: 15 dB less loss
        let b = band_gain(sr, sr, t60, 2.0);
        assert!((20.0 * f64::from(b).log10() - 15.0).abs() < 1e-4);
        assert_eq!(mix_gains(0.25), (1.0, 0.5));
        assert_eq!(mix_gains(0.75), (0.5, 1.0));
    }
}
