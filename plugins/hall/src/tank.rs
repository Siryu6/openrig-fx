//! The late reverb: input diffusion, then a feedback delay network of
//! eight lines (J.-M. Jot and A. Chaigne, "Digital Delay Networks for
//! Designing Artificial Reverberators", AES 90th Convention, 1991).
//!
//! Each side's input passes four all-passes that smear it into a dense
//! cloud, then enters four of the eight lines (the left the even ones,
//! the right the odd ones). The lines' outputs are mixed by a Householder
//! reflection, orthogonal, so every line feeds every other and the loop
//! keeps its energy, and written back. Their lengths spread over an
//! octave around a mean set by the space and scaled by the size; each one
//! is read by a first-order all-pass interpolator (flat: a cubic one
//! would take more highs away on every turn than the damping asks for)
//! moved by its own slow sine, so the
//! modes of the network keep shifting and sustained notes do not ring.
//!
//! The decay is set as a reverberation time per line: its gain is
//! `10^(−3·L/(fs·T60))` for its length `L`, and its absorbent shelves
//! (Jot's method) give the lows and the highs their own time. Every
//! line loses the same level per second, so the tail falls at the set
//! rate whatever the size; the decay curve a host draws from the roles
//! is the one the hall has.

use crate::space::{DIFFUSERS, LINES, SPACES, Space, largest_excursion_ms, longest_line_ms};
use orx_dsp::delay::{AllpassReader, DelayLine};
use orx_dsp::lfo::Phasor;
use orx_dsp::math::sin_turns;
use orx_dsp::reverb::{Absorbent, Allpass, DecayBands, householder8, loop_gain};

/// Rates of the lines' modulation, Hz: slow, unrelated
const MOD_HZ: [f64; LINES] = [0.31, 0.37, 0.43, 0.53, 0.61, 0.71, 0.83, 0.97];
/// Signs of the input into the lines
const INJECT: [f32; LINES] = [1.0, 1.0, -1.0, 1.0, 1.0, -1.0, -1.0, -1.0];
/// Signs of the left (even lines) and right (odd lines) outputs
const OUT: [f32; LINES] = [1.0, 1.0, -1.0, 1.0, 1.0, -1.0, -1.0, -1.0];
/// Input level into each line (four lines per side)
const INPUT_GAIN: f32 = 0.5;
/// Largest size, as a factor
pub(crate) const MAX_SIZE: f64 = 1.5;
/// The right side's input all-passes are this much longer
const RIGHT_DIFFUSERS: f64 = 1.13;

/// Input all-passes of a space, both sides
struct Diffusers {
    sides: [[Allpass; DIFFUSERS]; 2],
    gain: f32,
    /// Their total length, samples
    len: usize,
}

impl Diffusers {
    fn new(space: &Space, sample_rate: f64) -> Self {
        let samples = |ms: f64| (ms * 0.001 * sample_rate).round().max(1.0) as usize;
        let sides = [1.0, RIGHT_DIFFUSERS].map(|k| space.diffusers.map(|ms| Allpass::new(samples(ms * k), 0)));
        let len = sides.iter().map(|s| s.iter().map(Allpass::len).sum::<usize>()).max().unwrap_or(0);
        Self { sides, gain: space.diffusion, len }
    }

    fn reset(&mut self) {
        for a in self.sides.iter_mut().flatten() {
            a.reset();
        }
    }
}

/// The late reverb
pub(crate) struct Tank {
    sample_rate: f64,
    /// Input all-passes of each space
    diffusers: [Diffusers; 3],
    lines: [DelayLine; LINES],
    /// All-pass interpolated reads: flat, so a fractional length takes no
    /// highs away and the decay of the highs stays as set
    readers: [AllpassReader; LINES],
    absorbents: [Absorbent; LINES],
    lfos: [Phasor; LINES],
    /// The space in use
    space: usize,
    /// Lengths of the lines at size 100 %, samples
    lengths: [f64; LINES],
    /// Largest excursion of the modulation at 100 %, samples
    excursion: f32,
    /// Mid-band loop gain of each line
    gains: [f32; LINES],
}

impl Tank {
    pub(crate) fn new(sample_rate: f64) -> Self {
        let room = (longest_line_ms() * MAX_SIZE + largest_excursion_ms()) * 0.001 * sample_rate;
        let mut t = Self {
            sample_rate,
            diffusers: SPACES.each_ref().map(|s| Diffusers::new(s, sample_rate)),
            lines: core::array::from_fn(|_| DelayLine::new(room.ceil() as usize + 8)),
            readers: [AllpassReader::default(); LINES],
            absorbents: [Absorbent::new(sample_rate); LINES],
            lfos: MOD_HZ.map(|hz| Phasor::new(hz, sample_rate)),
            space: 1,
            lengths: [0.0; LINES],
            excursion: 0.0,
            gains: [0.0; LINES],
        };
        t.set_space(1);
        t.reset();
        t
    }

    pub(crate) fn reset(&mut self) {
        for d in self.diffusers.iter_mut() {
            d.reset();
        }
        for l in self.lines.iter_mut() {
            l.reset();
        }
        for r in self.readers.iter_mut() {
            r.reset();
        }
        for a in self.absorbents.iter_mut() {
            a.reset();
        }
        for (k, lfo) in self.lfos.iter_mut().enumerate() {
            lfo.set_phase(k as f64 / LINES as f64);
        }
    }

    /// Use space `index` (the lines keep what they hold: reset them first
    /// for a clean change)
    pub(crate) fn set_space(&mut self, index: usize) {
        let index = index.min(SPACES.len() - 1);
        let space = &SPACES[index];
        let ms = self.sample_rate * 0.001;
        self.space = index;
        self.lengths = space.lines.map(|l| l * ms);
        self.excursion = (space.excursion_ms * ms) as f32;
    }

    /// Input diffusion plus the longest line at the largest size, samples:
    /// after this long without sound above silence written, the hall is
    /// silent
    pub(crate) fn reach(&self) -> usize {
        let diffusion = self.diffusers.iter().map(|d| d.len).max().unwrap_or(0);
        diffusion + self.lines[0].max_delay() + 8
    }

    /// Set the loop gains for `decay` at `size` (a factor)
    pub(crate) fn set_decay(&mut self, decay: &DecayBands, size: f64) {
        let sr = self.sample_rate;
        for ((g, a), len) in self.gains.iter_mut().zip(self.absorbents.iter_mut()).zip(self.lengths) {
            let len = len * size;
            *g = loop_gain(len, sr, decay.seconds) as f32;
            a.set_bands(sr, decay, len);
        }
    }

    /// One sample. `input` is the left and right input, `size` scales the
    /// lines, `depth` (0 to 1) the modulation, `hold` (0 to 1) moves every
    /// loop gain towards 1 (freeze). Returns the left and right outputs and
    /// the largest level written.
    #[inline]
    pub(crate) fn process(&mut self, input: [f32; 2], size: f64, depth: f32, hold: f32) -> ([f32; 2], f32) {
        let d = &mut self.diffusers[self.space];
        let g = d.gain;
        let mut diffused = [0.0f32; 2];
        for ((v, side), x) in diffused.iter_mut().zip(d.sides.iter_mut()).zip(input) {
            *v = side.iter_mut().fold(x, |v, ap| ap.process(v, g, 1.0));
        }

        let excursion = depth * self.excursion;
        let mut y = [0.0f32; LINES];
        for (k, y) in y.iter_mut().enumerate() {
            let wobble = excursion * sin_turns(self.lfos[k].next() as f32);
            // Read before the write: `read(d − 1)` is `d` samples ago
            let at = (self.lengths[k] * size - 1.0) as f32 + wobble;
            let gain = self.gains[k] + (1.0 - self.gains[k]) * hold;
            *y = self.absorbents[k].process(self.readers[k].read(&self.lines[k], at) * gain, hold);
        }
        let mut out = [0.0f32; 2];
        for (k, v) in y.iter().enumerate() {
            out[k & 1] += OUT[k] * v;
        }

        householder8(&mut y);
        let mut written = 0.0f32;
        for (k, v) in y.iter().enumerate() {
            let w = v + INJECT[k] * INPUT_GAIN * diffused[k & 1];
            self.lines[k].write(w);
            written = written.max(w.abs());
        }
        (out, written)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f64 = 48_000.0;

    fn bands(seconds: f64) -> DecayBands {
        DecayBands { seconds, low: 1.0, high: 1.0, crossover_low: 250.0, crossover_high: 4000.0 }
    }

    /// Energy slope of the impulse response between `t0` and `t1`, dB/s
    fn slope(tank: &mut Tank, size: f64, t0: f64, t1: f64) -> f64 {
        let n = ((t1 + 0.4) * SR) as usize;
        let energy: Vec<f64> = (0..n)
            .map(|i| {
                let x = if i == 0 { 1.0 } else { 0.0 };
                let (o, _) = tank.process([x, x], size, 0.0, 0.0);
                f64::from(o[0] * o[0] + o[1] * o[1])
            })
            .collect();
        let window = |from: f64| {
            let a = (from * SR) as usize;
            // A few turns of the longest lines, so their echoes average out
            energy[a..a + (0.3 * SR) as usize].iter().sum::<f64>()
        };
        10.0 * (window(t1) / window(t0)).log10() / (t1 - t0)
    }

    #[test]
    fn every_space_falls_60_db_in_the_decay_time() {
        for space in 0..3 {
            for (seconds, size) in [(1.0, 0.5), (3.0, 1.5)] {
                let mut t = Tank::new(SR);
                t.set_space(space);
                t.set_decay(&bands(seconds), size);
                let s = slope(&mut t, size, 0.3 * seconds, 1.1 * seconds);
                assert!((s + 60.0 / seconds).abs() < 0.03 * 60.0 / seconds, "space {space}, {seconds} s: {s} dB/s");
            }
        }
    }

    #[test]
    fn a_held_tank_keeps_its_energy() {
        let mut t = Tank::new(SR);
        t.set_decay(&bands(0.5), 1.0);
        for i in 0..4800 {
            t.process([if i < 100 { 0.5 } else { 0.0 }; 2], 1.0, 0.0, 0.0);
        }
        let level =
            |t: &mut Tank| (0..48_000).map(|_| f64::from(t.process([0.0; 2], 1.0, 0.0, 1.0).0[0]).powi(2)).sum::<f64>();
        let a = level(&mut t);
        let b = level(&mut t);
        assert!((10.0 * (b / a).log10()).abs() < 0.5, "{a} then {b}");
    }
}
