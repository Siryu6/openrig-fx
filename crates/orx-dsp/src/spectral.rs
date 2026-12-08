//! Short-time Fourier analysis and resynthesis (phase vocoder pieces).
//!
//! - [`History`]: the last samples of a signal, from which frames ending
//!   at any recent time are copied (a freeze captures what was played
//!   just before the press);
//! - [`Analyzer`]: Hann-windowed frames through a [`RealFft`], read as
//!   magnitude, phase and the frequency of each bin, estimated from the
//!   phase advance between two frames a known hop apart (the phase
//!   vocoder estimate: exact for a steady partial within a few bins of the
//!   bin);
//! - [`OverlapAdd`]: windowed frames summed on a running output, with
//!   frames allowed to start in the past (only their part still to come is
//!   added).
//!
//! Phases and frequencies are in turns (and turns per sample), so wrapping
//! is a rounding and no `2π` creeps into the code. With the periodic Hann
//! window used for both analysis and synthesis and a hop of a quarter
//! frame, the windows squared sum to exactly 1.5 everywhere
//! ([`HANN_SQUARED_SUM_QUARTER`]): frames resynthesised with the phases
//! advanced at their bins' frequencies rebuild a steady signal exactly.

use crate::alloc;
use crate::fft::{Complex, RealFft};

/// Sum of the squared periodic Hann windows at a hop of a quarter frame
pub const HANN_SQUARED_SUM_QUARTER: f32 = 1.5;

/// Periodic Hann window of `n` points (the DFT-even window, whose shifted
/// copies sum to a constant)
pub fn hann(n: usize) -> Box<[f32]> {
    alloc::from_fn(n, |i| {
        let a = core::f64::consts::TAU * i as f64 / n as f64;
        (0.5 - 0.5 * a.cos()) as f32
    })
}

/// `x` wrapped to [-0.5, 0.5) turns
#[inline]
pub fn wrap_turns(x: f64) -> f64 {
    x - (x + 0.5).floor()
}

/// `x` wrapped to [-0.5, 0.5) turns
#[inline]
pub fn wrap_turns_f32(x: f32) -> f32 {
    x - (x + 0.5).floor()
}

/// Frequency of bin `k` of an `n`-point frame, turns per sample, from the
/// phase advance `advance` (turns) between two frames `hop` samples apart:
/// the bin's centre plus the deviation the advance shows. Unambiguous for
/// a partial within `n / (2·hop)` bins of `k`.
#[inline]
pub fn bin_frequency(k: usize, n: usize, advance: f64, hop: usize) -> f64 {
    let centre = k as f64 / n as f64;
    let hop = hop.max(1) as f64;
    centre + wrap_turns(advance - centre * hop) / hop
}

/// The last samples of a signal
pub struct History {
    buf: Box<[f32]>,
    mask: usize,
    /// Index where the next sample goes
    pos: usize,
}

impl History {
    /// Room for at least `len` samples
    pub fn new(len: usize) -> Self {
        let len = len.max(2).next_power_of_two();
        Self { buf: alloc::zeroed(len), mask: len - 1, pos: 0 }
    }

    /// Samples it holds
    pub fn capacity(&self) -> usize {
        self.buf.len()
    }

    pub fn reset(&mut self) {
        self.buf.fill(0.0);
        self.pos = 0;
    }

    #[inline]
    pub fn push(&mut self, x: f32) {
        if let Some(slot) = self.buf.get_mut(self.pos) {
            *slot = x;
        }
        self.pos = (self.pos + 1) & self.mask;
    }

    /// Copy into `out` the `out.len()` samples that end `ago` samples
    /// before the last one pushed (0: they end with it). Samples older
    /// than the capacity read as silence.
    pub fn copy_ending(&self, ago: usize, out: &mut [f32]) {
        let len = out.len();
        let cap = self.buf.len();
        for (i, y) in out.iter_mut().enumerate() {
            // How far back sample i is from the last pushed sample
            let back = ago + (len - i);
            *y = if back > cap {
                0.0
            } else {
                self.buf.get(self.pos.wrapping_sub(back) & self.mask).copied().unwrap_or(0.0)
            };
        }
    }
}

/// One analysed frame: magnitude, phase (turns) at the frame's first
/// sample and frequency (turns per sample) of each bin
pub struct Bins {
    pub magnitude: Box<[f32]>,
    pub phase: Box<[f32]>,
    pub frequency: Box<[f64]>,
}

impl Bins {
    pub fn new(bins: usize) -> Self {
        Self { magnitude: alloc::zeroed(bins), phase: alloc::zeroed(bins), frequency: alloc::filled(bins) }
    }
}

/// Hann-windowed analysis of frames of a fixed size
pub struct Analyzer {
    fft: RealFft,
    window: Box<[f32]>,
    frame: Box<[f32]>,
    spectrum: Box<[Complex]>,
    previous: Box<[f32]>,
}

impl Analyzer {
    /// Frames of `n` samples (a power of two)
    pub fn new(n: usize) -> Self {
        let fft = RealFft::new(n);
        let n = fft.len();
        let bins = fft.bins();
        Self {
            fft,
            window: hann(n),
            frame: alloc::zeroed(n),
            spectrum: alloc::filled(bins),
            previous: alloc::zeroed(bins),
        }
    }

    pub fn len(&self) -> usize {
        self.fft.len()
    }

    pub fn is_empty(&self) -> bool {
        false
    }

    pub fn bins(&self) -> usize {
        self.fft.bins()
    }

    pub fn window(&self) -> &[f32] {
        &self.window
    }

    /// Spectrum of the windowed frame of `history` ending `ago` samples
    /// before its last sample
    pub fn spectrum(&mut self, history: &History, ago: usize) -> &[Complex] {
        history.copy_ending(ago, &mut self.frame);
        for (x, w) in self.frame.iter_mut().zip(self.window.iter()) {
            *x *= w;
        }
        self.fft.forward(&self.frame, &mut self.spectrum);
        &self.spectrum
    }

    /// Analyse `frames` frames of `history` (at least 2) spaced by `hop`,
    /// the last ending with its last sample: magnitudes are the RMS over
    /// the frames, phases those of the last frame, frequencies the mean of
    /// the phase vocoder estimates between neighbouring frames.
    pub fn analyze(&mut self, history: &History, frames: usize, hop: usize, out: &mut Bins) {
        let n = self.len();
        let frames = frames.max(2);
        out.magnitude.fill(0.0);
        out.frequency.fill(0.0);
        for f in 0..frames {
            // Oldest first
            let ago = (frames - 1 - f) * hop;
            history.copy_ending(ago, &mut self.frame);
            for (x, w) in self.frame.iter_mut().zip(self.window.iter()) {
                *x *= w;
            }
            self.fft.forward(&self.frame, &mut self.spectrum);
            let bins = self.spectrum.iter().zip(out.magnitude.iter_mut()).zip(out.frequency.iter_mut());
            for (k, ((z, m), freq)) in bins.enumerate() {
                *m += z.norm_sqr();
                let phase = z.arg_turns();
                if f > 0 {
                    let previous = self.previous.get(k).copied().unwrap_or(0.0);
                    *freq += bin_frequency(k, n, f64::from(phase - previous), hop);
                }
                if let Some(p) = self.previous.get_mut(k) {
                    *p = phase;
                }
            }
        }
        let (power, estimates) = (1.0 / frames as f32, 1.0 / (frames - 1) as f64);
        for m in out.magnitude.iter_mut() {
            *m = (*m * power).sqrt();
        }
        for f in out.frequency.iter_mut() {
            *f *= estimates;
        }
        out.phase.copy_from_slice(&self.previous);
    }
}

/// Running sum of overlapping frames
pub struct OverlapAdd {
    buf: Box<[f32]>,
    mask: usize,
    /// Index of the next output sample
    pos: usize,
}

impl OverlapAdd {
    /// Frames of up to `n` samples
    pub fn new(n: usize) -> Self {
        let len = n.max(2).next_power_of_two();
        Self { buf: alloc::zeroed(len), mask: len - 1, pos: 0 }
    }

    pub fn reset(&mut self) {
        self.buf.fill(0.0);
        self.pos = 0;
    }

    /// Add `frame` starting `start` samples from the next output sample
    /// (negative: a frame that started in the past, whose remaining part is
    /// added). Parts beyond the buffer are dropped.
    pub fn add(&mut self, start: isize, frame: &[f32]) {
        let cap = self.buf.len() as isize;
        for (i, x) in frame.iter().enumerate() {
            let at = start + i as isize;
            if (0..cap).contains(&at)
                && let Some(slot) = self.buf.get_mut((self.pos + at as usize) & self.mask)
            {
                *slot += x;
            }
        }
    }

    /// The next output sample (its slot is cleared for later frames)
    #[inline]
    pub fn next(&mut self) -> f32 {
        let y = self.buf.get_mut(self.pos).map(core::mem::take).unwrap_or(0.0);
        self.pos = (self.pos + 1) & self.mask;
        y
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hann_squared_sums_to_one_and_a_half_at_a_quarter_hop() {
        let n = 64;
        let w = hann(n);
        for t in 0..n / 4 {
            let s: f32 = (0..4).map(|k| w[t + k * n / 4].powi(2)).sum();
            assert!((s - HANN_SQUARED_SUM_QUARTER).abs() < 1e-6, "{t}: {s}");
        }
    }

    #[test]
    fn the_phase_vocoder_finds_a_partial_between_bins() {
        let n = 1024;
        let sr = 48_000.0;
        let freq = 441.7;
        let mut h = History::new(2 * n);
        for i in 0..2 * n {
            h.push((core::f64::consts::TAU * freq * i as f64 / sr).sin() as f32);
        }
        let mut a = Analyzer::new(n);
        let mut bins = Bins::new(a.bins());
        a.analyze(&h, 3, n / 8, &mut bins);
        let peak =
            (1..bins.magnitude.len()).max_by(|x, y| bins.magnitude[*x].total_cmp(&bins.magnitude[*y])).unwrap_or(0);
        for k in peak - 1..=peak + 1 {
            let f = bins.frequency[k] * sr;
            assert!((f - freq).abs() < 0.05, "bin {k}: {f} Hz");
        }
        // A full-scale sine peaks near n/4 under a Hann window
        assert!((bins.magnitude[peak] / (n as f32 / 4.0) - 1.0).abs() < 0.2);
    }

    #[test]
    fn history_copies_the_frame_ending_where_asked() {
        let mut h = History::new(16);
        for i in 0..20 {
            h.push(i as f32);
        }
        let mut out = [0.0; 4];
        h.copy_ending(0, &mut out);
        assert_eq!(out, [16.0, 17.0, 18.0, 19.0]);
        h.copy_ending(3, &mut out);
        assert_eq!(out, [13.0, 14.0, 15.0, 16.0]);
        // Older than the capacity: silence
        h.copy_ending(14, &mut out);
        assert_eq!(out, [0.0, 0.0, 4.0, 5.0]);
    }

    #[test]
    fn overlap_add_keeps_the_part_still_to_come() {
        let mut ola = OverlapAdd::new(8);
        ola.add(-2, &[1.0, 2.0, 3.0, 4.0]);
        ola.add(1, &[10.0]);
        let out: Vec<f32> = (0..4).map(|_| ola.next()).collect();
        assert_eq!(out, [3.0, 14.0, 0.0, 0.0]);
    }
}
