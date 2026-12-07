//! Parts of bucket-brigade (BBD) voicings.
//!
//! A BBD line is noisy and has little headroom, so analog choruses and
//! echoes wrap it in a 2:1 compander (an NE570 or NE571): before the line
//! a compressor halves the level in dB around a reference, after it an
//! expander doubles it back. In steady state the pair is transparent;
//! the line's hiss is lowered with quiet signals and rides up under loud
//! ones, and since each side follows its own signal through its own
//! rectifier, attacks come out slightly softened and the release
//! breathes. [`Compander`] is that pair, each side a full-wave rectifier
//! averaged by one RC, as on the chip.

use crate::modulation::Lag;

/// Level where the compressor and expander have unity gain (−12 dBFS)
const REFERENCE: f32 = 0.25;
/// Lowest level the rectifiers report: caps the compressor's gain at
/// +32 dB on silence (a real one stops at its rectifier's offset)
const FLOOR: f32 = 1e-4;
/// Time constant of the rectifiers' averaging, ms (the same both ways:
/// a faster rise would read a sine above its mean)
const AVERAGE_MS: f64 = 10.0;
/// Average of a full-wave rectified sine over its peak: the rectifiers
/// read sine levels in peak terms
const RECTIFIED_SINE: f32 = 2.0 / core::f32::consts::PI;

/// 2:1 compressor before a line and 1:2 expander after it
#[derive(Debug, Clone, Copy)]
pub struct Compander {
    compress: Lag,
    expand: Lag,
}

impl Compander {
    pub fn new(sample_rate: f64) -> Self {
        let lag = Lag::new(AVERAGE_MS, AVERAGE_MS, sample_rate, FLOOR);
        Self { compress: lag, expand: lag }
    }

    pub fn reset(&mut self) {
        self.compress.reset(FLOOR);
        self.expand.reset(FLOOR);
    }

    /// Compressed `x`: level `L` comes out at `√(L·ref)`
    #[inline]
    pub fn compress(&mut self, x: f32) -> f32 {
        let level = self.compress.process(x.abs() * (1.0 / RECTIFIED_SINE)).max(FLOOR);
        x * (REFERENCE / level).sqrt()
    }

    /// Expanded `x`: level `L` comes out at `L²/ref`
    #[inline]
    pub fn expand(&mut self, x: f32) -> f32 {
        let level = self.expand.process(x.abs() * (1.0 / RECTIFIED_SINE)).max(FLOOR);
        x * (level * (1.0 / REFERENCE))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(amp: f32, i: usize) -> f32 {
        amp * crate::math::sin_turns(i as f32 * 440.0 / 48_000.0)
    }

    fn peak(xs: impl Iterator<Item = f32>) -> f32 {
        xs.fold(0.0, |m, x| m.max(x.abs()))
    }

    #[test]
    fn halves_then_doubles_the_level_in_db() {
        for amp in [0.01, 0.1, 0.5] {
            let mut c = Compander::new(48_000.0);
            let mid: Vec<f32> = (0..48_000).map(|i| c.compress(sine(amp, i))).collect();
            let out: Vec<f32> = mid.iter().map(|x| c.expand(*x)).collect();
            let mid_peak = peak(mid[24_000..].iter().copied());
            let out_peak = peak(out[24_000..].iter().copied());
            // Compressed to the geometric mean with the reference, give or
            // take the ripple of the averaging
            let expected = (amp * REFERENCE).sqrt();
            assert!((mid_peak / expected - 1.0).abs() < 0.08, "{amp}: compressed peak {mid_peak}, {expected}");
            assert!((out_peak / amp - 1.0).abs() < 0.03, "{amp}: round trip peak {out_peak}");
        }
    }

    #[test]
    fn quiet_noise_inside_is_pushed_down() {
        // Hiss added between the two sides comes out far quieter
        let mut c = Compander::new(48_000.0);
        let mut rng = crate::noise::Rng::new(1);
        let out: Vec<f32> = (0..48_000)
            .map(|_| {
                let inside = c.compress(0.0) + 1e-3 * rng.bipolar();
                c.expand(inside)
            })
            .collect();
        let level = peak(out[24_000..].iter().copied());
        assert!(level < 1e-5, "{level}");
    }
}
