//! Delay lines with fractional reads.
//!
//! A [`DelayLine`] is a power-of-two ring buffer sized at construction for
//! the longest delay it will serve. Convention: [`DelayLine::write`] the
//! current input first, then read; `read(0)` is that input, `read(d)` the
//! input of `d` samples ago.
//!
//! Interpolators, from cheapest to best:
//! - [`DelayLine::read_linear`]: 2 points; dulls highs (-3.9 dB at
//!   Nyquist/2 with half-sample delay). Fine for slow chorus.
//! - [`DelayLine::read_hermite`]: 4-point cubic Hermite (Catmull-Rom);
//!   the usual choice for modulated delays.
//! - [`DelayLine::read_lagrange`]: 4-point third-order Lagrange; flatter
//!   magnitude than Hermite, slightly more ripple in phase.
//! - [`SincReader`]: 8-point Kaiser-windowed sinc from a table of 256
//!   phases; within 0.13 dB up to a third of the sample rate (16 kHz at
//!   48 kHz) whatever the fraction, where Hermite droops by 2.5 dB at half
//!   a sample. For combs at short delays (flangers), whose high notches
//!   and resonances would otherwise pulse as the read head crosses
//!   samples. Delays of 3 samples or more.
//! - [`AllpassReader`]: first-order Thiran all-pass; flat magnitude, for
//!   fixed or slowly moving delays inside feedback loops (reverbs, physical
//!   models). Not for fast modulation (its state lags).

use crate::alloc;

/// Ring buffer of samples
pub struct DelayLine {
    buf: Box<[f32]>,
    mask: usize,
    /// Index of the last written sample
    pos: usize,
}

/// Points around the read position used by 4-point interpolators
const GUARD: usize = 4;

impl DelayLine {
    /// A line able to delay by up to `max_delay` samples (any read method)
    pub fn new(max_delay: usize) -> Self {
        let len = (max_delay.saturating_add(GUARD)).next_power_of_two().max(8);
        Self { buf: alloc::zeroed(len), mask: len - 1, pos: 0 }
    }

    /// Longest delay a read may ask for (cubic reads: one less)
    pub fn max_delay(&self) -> usize {
        self.buf.len() - GUARD
    }

    pub fn reset(&mut self) {
        self.buf.fill(0.0);
        self.pos = 0;
    }

    /// Append the current input sample
    #[inline]
    pub fn write(&mut self, x: f32) {
        self.pos = (self.pos + 1) & self.mask;
        // `pos` is masked: always in range
        if let Some(slot) = self.buf.get_mut(self.pos) {
            *slot = x;
        }
    }

    /// Sample written `d` writes ago (`d` clamped to the capacity)
    #[inline]
    pub fn read(&self, d: usize) -> f32 {
        let d = d.min(self.mask);
        self.buf.get((self.pos.wrapping_sub(d)) & self.mask).copied().unwrap_or(0.0)
    }

    /// Integer part (clamped) and fraction of a delay, for a reader that
    /// needs `before` points before it and `after` after
    #[inline]
    fn split(&self, d: f32, min: f32) -> (usize, f32) {
        let max = (self.max_delay() - 1) as f32;
        let d = if d >= min { if d <= max { d } else { max } } else { min };
        let i = d as usize; // d ≥ 0: truncation is floor
        (i, d - i as f32)
    }

    /// Linear interpolation, `d` ≥ 0
    #[inline]
    pub fn read_linear(&self, d: f32) -> f32 {
        let (i, t) = self.split(d, 0.0);
        let a = self.read(i);
        let b = self.read(i + 1);
        a + (b - a) * t
    }

    /// 4-point cubic Hermite (Catmull-Rom), `d` ≥ 1
    #[inline]
    pub fn read_hermite(&self, d: f32) -> f32 {
        let (i, t) = self.split(d, 1.0);
        let (xm1, x0, x1, x2) = (self.read(i - 1), self.read(i), self.read(i + 1), self.read(i + 2));
        let c1 = 0.5 * (x1 - xm1);
        let c2 = xm1 - 2.5 * x0 + 2.0 * x1 - 0.5 * x2;
        let c3 = 0.5 * (x2 - xm1) + 1.5 * (x0 - x1);
        ((c3 * t + c2) * t + c1) * t + x0
    }

    /// 4-point third-order Lagrange, `d` ≥ 1
    #[inline]
    pub fn read_lagrange(&self, d: f32) -> f32 {
        let (i, t) = self.split(d, 1.0);
        let (xm1, x0, x1, x2) = (self.read(i - 1), self.read(i), self.read(i + 1), self.read(i + 2));
        // Nodes at -1, 0, 1, 2; evaluate at t
        let (tm1, t0, t1, t2) = (t + 1.0, t, t - 1.0, t - 2.0);
        let lm1 = -t0 * t1 * t2 / 6.0;
        let l0 = tm1 * t1 * t2 / 2.0;
        let l1 = -tm1 * t0 * t2 / 2.0;
        let l2 = tm1 * t0 * t1 / 6.0;
        xm1 * lm1 + x0 * l0 + x1 * l1 + x2 * l2
    }
}

/// Points of the [`SincReader`], and phases of its table
const SINC_TAPS: usize = 8;
const SINC_PHASES: usize = 256;
/// Kaiser window of the sinc: flattest pass band for 8 points
const SINC_BETA: f64 = 4.0;

/// Modified Bessel function of the first kind, order 0 (series)
fn bessel_i0(x: f64) -> f64 {
    let (mut sum, mut term) = (1.0, 1.0);
    let q = 0.25 * x * x;
    for k in 1..40 {
        term *= q / (k * k) as f64;
        sum += term;
        if term < 1e-17 * sum {
            break;
        }
    }
    sum
}

/// Windowed-sinc fractional reader of a [`DelayLine`].
///
/// A delay `d = i + t` is read from the 8 samples at delays `i − 3` to
/// `i + 4`, weighted by a sinc centred on `d` under a Kaiser window
/// (β = 4) spanning ±4 samples. The weights come from a table of 256
/// fractions, each row normalised to unity gain at DC, and are
/// interpolated linearly between rows, so the read moves smoothly with
/// `d`. Integer delays read the sample exactly.
pub struct SincReader {
    /// `SINC_PHASES + 1` rows of `SINC_TAPS` weights
    table: Box<[f32]>,
}

impl Default for SincReader {
    fn default() -> Self {
        Self::new()
    }
}

impl SincReader {
    /// Shortest delay it reads (shorter ones are clamped)
    pub const MIN_DELAY: f32 = 3.0;

    pub fn new() -> Self {
        let mut table = alloc::zeroed((SINC_PHASES + 1) * SINC_TAPS);
        let half = (SINC_TAPS / 2) as f64;
        let norm = bessel_i0(SINC_BETA);
        for (p, row) in table.as_chunks_mut::<SINC_TAPS>().0.iter_mut().enumerate() {
            let t = p as f64 / SINC_PHASES as f64;
            if p == 0 || p == SINC_PHASES {
                // Whole samples: exactly the sample, no rounding residue
                row.fill(0.0);
                if let Some(w) = row.get_mut(if p == 0 { 3 } else { 4 }) {
                    *w = 1.0;
                }
                continue;
            }
            let mut w = [0.0f64; SINC_TAPS];
            for (k, w) in w.iter_mut().enumerate() {
                let x = k as f64 - 3.0 - t;
                let r = (x / half).clamp(-1.0, 1.0);
                let window = bessel_i0(SINC_BETA * (1.0 - r * r).sqrt()) / norm;
                let px = core::f64::consts::PI * x;
                *w = window * px.sin() / px;
            }
            let sum: f64 = w.iter().sum();
            for (out, w) in row.iter_mut().zip(w) {
                *out = (w / sum) as f32;
            }
        }
        Self { table }
    }

    /// Read `line` at delay `d` ≥ [`SincReader::MIN_DELAY`]
    #[inline]
    pub fn read(&self, line: &DelayLine, d: f32) -> f32 {
        let (i, t) = line.split(d, Self::MIN_DELAY);
        let pos = t * SINC_PHASES as f32;
        let p = (pos as usize).min(SINC_PHASES - 1);
        let f = pos - p as f32;
        let (Some(a), Some(b)) = (
            self.table.get(p * SINC_TAPS..(p + 1) * SINC_TAPS),
            self.table.get((p + 1) * SINC_TAPS..(p + 2) * SINC_TAPS),
        ) else {
            return 0.0;
        };
        let mut y = 0.0;
        for (k, (a, b)) in a.iter().zip(b).enumerate() {
            // Tap k sits at delay i + k − 3 (i ≥ 3)
            y += (a + (b - a) * f) * line.read(i + k - 3);
        }
        y
    }
}

/// First-order all-pass (Thiran) fractional reader of a [`DelayLine`]
#[derive(Debug, Clone, Copy, Default)]
pub struct AllpassReader {
    prev: f32,
}

impl AllpassReader {
    pub fn reset(&mut self) {
        self.prev = 0.0;
    }

    /// Read at delay `d` ≥ 1. Call once per sample, after the write.
    #[inline]
    pub fn read(&mut self, line: &DelayLine, d: f32) -> f32 {
        let (mut i, mut f) = line.split(d, 1.0);
        // Keep the fraction in [0.1, 1.1): the pole stays away from -1
        if f < 0.1 && i > 1 {
            i -= 1;
            f += 1.0;
        }
        let eta = (1.0 - f) / (1.0 + f);
        let y = eta * (line.read(i) - self.prev) + line.read(i + 1);
        self.prev = crate::math::flush_tiny(y);
        y
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::f64::consts::TAU;

    #[test]
    fn integer_delay_is_exact() {
        let mut line = DelayLine::new(100);
        for n in 0..300 {
            line.write(n as f32);
            if n >= 100 {
                assert_eq!(line.read(100), (n - 100) as f32);
                assert_eq!(line.read_hermite(37.0), (n - 37) as f32);
                assert_eq!(line.read_lagrange(37.0), (n - 37) as f32);
                assert_eq!(line.read_linear(0.0), n as f32);
            }
        }
    }

    /// Error of each interpolator on a delayed sine, against the exact one
    fn error(read: impl Fn(&DelayLine) -> f32, freq: f64, d: f64) -> f64 {
        let fs = 48_000.0;
        let mut line = DelayLine::new(64);
        let mut worst = 0.0f64;
        for n in 0..2000 {
            line.write((TAU * freq * n as f64 / fs).sin() as f32);
            if n > 100 {
                let exact = (TAU * freq * (n as f64 - d) / fs).sin();
                worst = worst.max((read(&line) as f64 - exact).abs());
            }
        }
        worst
    }

    #[test]
    fn fractional_reads_are_accurate() {
        let d = 10.37;
        let lin = error(|l| l.read_linear(d as f32), 1000.0, d);
        let her = error(|l| l.read_hermite(d as f32), 1000.0, d);
        let lag = error(|l| l.read_lagrange(d as f32), 1000.0, d);
        assert!(lin < 1e-2, "linear {lin}");
        assert!(her < 2e-4, "hermite {her}");
        assert!(lag < 1e-4, "lagrange {lag}");
        assert!(lag < lin && her < lin);
    }

    #[test]
    fn sinc_reads_whole_samples_exactly() {
        let sinc = SincReader::new();
        let mut line = DelayLine::new(64);
        for n in 0..200 {
            line.write((n as f32 * 0.37).sin());
            if n > 40 {
                for d in [3usize, 4, 17, 40] {
                    assert_eq!(sinc.read(&line, d as f32), line.read(d));
                }
            }
        }
    }

    /// Amplitude of the `freq` component of `x` (whole periods)
    fn amplitude(x: &[f32], freq: f64, fs: f64) -> f64 {
        let (mut s, mut c) = (0.0, 0.0);
        for (n, v) in x.iter().enumerate() {
            let a = TAU * freq * n as f64 / fs;
            s += f64::from(*v) * a.sin();
            c += f64::from(*v) * a.cos();
        }
        2.0 * (s * s + c * c).sqrt() / x.len() as f64
    }

    #[test]
    fn sinc_is_flat_where_hermite_droops() {
        // A 16 kHz tone (a third of the rate) half a sample late: Hermite
        // loses 2.5 dB, the sinc reader stays within 0.15 dB
        let fs = 48_000.0;
        let freq = 16_000.0;
        let sinc = SincReader::new();
        let mut line = DelayLine::new(64);
        let (mut by_sinc, mut by_hermite) = (Vec::new(), Vec::new());
        for n in 0..3_100 {
            line.write((TAU * freq * n as f64 / fs).sin() as f32);
            if n >= 100 {
                by_sinc.push(sinc.read(&line, 10.5));
                by_hermite.push(line.read_hermite(10.5));
            }
        }
        let db = |x: f64| 20.0 * x.log10();
        let (s, h) = (db(amplitude(&by_sinc, freq, fs)), db(amplitude(&by_hermite, freq, fs)));
        assert!(s.abs() < 0.15, "sinc {s} dB");
        assert!(h < -2.0, "hermite {h} dB");
    }

    #[test]
    fn sinc_is_accurate_at_every_fraction() {
        let sinc = SincReader::new();
        for k in 0..20 {
            let d = 7.0 + k as f64 * 0.0517;
            let err = error(|l| sinc.read(l, d as f32), 1000.0, d);
            assert!(err < 2e-3, "{d}: {err}");
            let err = error(|l| sinc.read(l, d as f32), 12_000.0, d);
            assert!(err < 1e-2, "{d} at 12 kHz: {err}");
        }
    }

    #[test]
    fn allpass_has_the_right_phase_delay() {
        let d = 10.6f32;
        let mut reader = AllpassReader::default();
        let fs = 48_000.0;
        let freq = 200.0;
        let mut line = DelayLine::new(64);
        let mut worst = 0.0f64;
        for n in 0..20_000 {
            line.write((TAU * freq * n as f64 / fs).sin() as f32);
            let y = reader.read(&line, d);
            if n > 10_000 {
                let exact = (TAU * freq * (n as f64 - d as f64) / fs).sin();
                worst = worst.max((y as f64 - exact).abs());
            }
        }
        assert!(worst < 1e-3, "{worst}");
    }

    #[test]
    fn clamps_out_of_range_delays() {
        let mut line = DelayLine::new(16);
        line.write(1.0);
        for d in [-5.0, f32::NAN, 1e9, f32::INFINITY] {
            assert!(line.read_hermite(d).is_finite());
            assert!(line.read_linear(d).is_finite());
            assert!(SincReader::new().read(&line, d).is_finite());
        }
        assert!(line.read(usize::MAX).is_finite());
    }
}
