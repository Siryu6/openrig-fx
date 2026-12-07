//! A late reverb: input diffusion, then a feedback delay network of
//! eight lines (J.-M. Jot and A. Chaigne, "Digital Delay Networks for
//! Designing Artificial Reverberators", AES 90th Convention, 1991). OR
//! Hall, OR Shimmer and OR Swell share it.
//!
//! Each side's input passes four all-passes that smear it into a dense
//! cloud, then enters four of the eight lines (the left the even ones,
//! the right the odd ones). The lines' outputs are mixed by a Householder
//! reflection, orthogonal, so every line feeds every other and the loop
//! keeps its energy, and written back. Their lengths are set by a
//! [`TankSpace`] and scaled by the size; each one is read by a
//! first-order all-pass interpolator (flat: a cubic one would take more
//! highs away on every turn than the damping asks for) moved by its own
//! slow sine, so the modes of the network keep shifting and sustained
//! notes do not ring.
//!
//! The decay is set as a reverberation time per line: its gain is
//! `10^(−3·L/(fs·T60))` for its length `L`, and its absorbent shelves
//! (Jot's method) give the lows and the highs their own time. Every
//! line loses the same level per second, so the tail falls at the set
//! rate whatever the size; the decay curve a host draws from the roles
//! is the one the tank has.
//!
//! A processor can sit inside the loop ([`Tank::process_with`]): it gets
//! the lines' outputs after their loss, before the output taps and the
//! mixing. When it delays a line (a pitch shifter does), [`Tank::set_trim`]
//! shortens that line's read by as much, so the loop keeps its length.

use crate::delay::{AllpassReader, DelayLine};
use crate::lfo::Phasor;
use crate::math::sin_turns;
use crate::reverb::{Absorbent, Allpass, DecayBands, householder8, loop_gain};

/// Lines of the network
pub const LINES: usize = 8;
/// Input all-passes per side
pub const DIFFUSERS: usize = 4;

/// Rates of the lines' modulation, Hz: slow, unrelated
const MOD_HZ: [f64; LINES] = [0.31, 0.37, 0.43, 0.53, 0.61, 0.71, 0.83, 0.97];
/// Signs of the input into the lines
const INJECT: [f32; LINES] = [1.0, 1.0, -1.0, 1.0, 1.0, -1.0, -1.0, -1.0];
/// Signs of the left (even lines) and right (odd lines) outputs
const OUT: [f32; LINES] = [1.0, 1.0, -1.0, 1.0, 1.0, -1.0, -1.0, -1.0];
/// Input level into each line (four lines per side)
const INPUT_GAIN: f32 = 0.5;
/// The right side's input all-passes are this much longer
const RIGHT_DIFFUSERS: f64 = 1.13;

/// Line lengths relative to a space's mean: spread over about an octave,
/// none a simple ratio of another, so their echoes never pile up
pub const SPREAD: [f64; LINES] = [0.617, 0.703, 0.781, 0.869, 0.953, 1.061, 1.171, 1.297];

/// The lines of a space whose mean length is `mean_ms`, ms
pub const fn lines(mean_ms: f64) -> [f64; LINES] {
    let mut l = [0.0; LINES];
    let mut i = 0;
    while i < LINES {
        l[i] = SPREAD[i] * mean_ms;
        i += 1;
    }
    l
}

/// What a space sets in the tank, at size 100 %
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TankSpace {
    /// Input all-passes, ms (the right side's are 13 % longer)
    pub diffusers: [f64; DIFFUSERS],
    /// Gain of the input all-passes
    pub diffusion: f32,
    /// Lines, ms
    pub lines: [f64; LINES],
    /// Largest excursion of the line modulation at 100 %, ms
    pub excursion_ms: f64,
}

/// Input all-passes of a space, both sides
struct Diffusers {
    sides: [[Allpass; DIFFUSERS]; 2],
    gain: f32,
    /// Their total length, samples
    len: usize,
}

impl Diffusers {
    fn new(space: &TankSpace, sample_rate: f64) -> Self {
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

/// The late reverb, for `N` spaces
pub struct Tank<const N: usize> {
    sample_rate: f64,
    spaces: [TankSpace; N],
    /// Input all-passes of each space
    diffusers: [Diffusers; N],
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
    /// Samples a processor in the loop delays each line by
    trim: [f64; LINES],
    /// Largest excursion of the modulation at 100 %, samples
    excursion: f32,
    /// Mid-band loop gain of each line
    gains: [f32; LINES],
}

impl<const N: usize> Tank<N> {
    /// A tank for `spaces`, whose lines stretch up to `max_size` (a
    /// factor); it starts in the first space
    pub fn new(sample_rate: f64, spaces: [TankSpace; N], max_size: f64) -> Self {
        let longest = spaces.iter().flat_map(|s| s.lines).fold(0.0, f64::max);
        let excursion = spaces.iter().map(|s| s.excursion_ms).fold(0.0, f64::max);
        let room = (longest * max_size + excursion) * 0.001 * sample_rate;
        let mut t = Self {
            sample_rate,
            spaces,
            diffusers: core::array::from_fn(|k| Diffusers::new(&spaces[k], sample_rate)),
            lines: core::array::from_fn(|_| DelayLine::new(room.ceil() as usize + 8)),
            readers: [AllpassReader::default(); LINES],
            absorbents: [Absorbent::new(sample_rate); LINES],
            lfos: MOD_HZ.map(|hz| Phasor::new(hz, sample_rate)),
            space: 0,
            lengths: [0.0; LINES],
            trim: [0.0; LINES],
            excursion: 0.0,
            gains: [0.0; LINES],
        };
        t.set_space(0);
        t.reset();
        t
    }

    pub fn reset(&mut self) {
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
    pub fn set_space(&mut self, index: usize) {
        let index = index.min(N.saturating_sub(1));
        let Some(space) = self.spaces.get(index) else {
            return;
        };
        let ms = self.sample_rate * 0.001;
        self.space = index;
        self.lengths = space.lines.map(|l| l * ms);
        self.excursion = (space.excursion_ms * ms) as f32;
    }

    /// Line `line` reads `samples` earlier, for a processor in the loop
    /// that delays it by as much (at most its length less two samples, so
    /// the read stays behind the write)
    pub fn set_trim(&mut self, line: usize, samples: f64) {
        if let (Some(t), Some(len)) =
            (self.trim.get_mut(line), self.spaces.iter().map(|s| s.lines[line % LINES]).reduce(f64::min))
        {
            *t = samples.clamp(0.0, (len * 0.001 * self.sample_rate - 2.0).max(0.0));
        }
    }

    /// Input diffusion plus the longest line at the largest size, samples:
    /// after this long without sound above silence written, the tank is
    /// silent
    pub fn reach(&self) -> usize {
        let diffusion = self.diffusers.iter().map(|d| d.len).max().unwrap_or(0);
        diffusion + self.lines[0].max_delay() + 8
    }

    /// Set the loop gains for `decay` at `size` (a factor)
    pub fn set_decay(&mut self, decay: &DecayBands, size: f64) {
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
    pub fn process(&mut self, input: [f32; 2], size: f64, depth: f32, hold: f32) -> ([f32; 2], f32) {
        self.process_with(input, size, depth, hold, |_| {})
    }

    /// [`Tank::process`] with `inside` applied to the lines' outputs,
    /// after their loss and before the output taps and the mixing
    #[inline]
    pub fn process_with(
        &mut self,
        input: [f32; 2],
        size: f64,
        depth: f32,
        hold: f32,
        inside: impl FnOnce(&mut [f32; LINES]),
    ) -> ([f32; 2], f32) {
        let mut diffused = [0.0f32; 2];
        if let Some(d) = self.diffusers.get_mut(self.space) {
            let g = d.gain;
            for ((v, side), x) in diffused.iter_mut().zip(d.sides.iter_mut()).zip(input) {
                *v = side.iter_mut().fold(x, |v, ap| ap.process(v, g, 1.0));
            }
        }

        let excursion = depth * self.excursion;
        let mut y = [0.0f32; LINES];
        for (k, y) in y.iter_mut().enumerate() {
            let wobble = excursion * sin_turns(self.lfos[k].next() as f32);
            // Read before the write: `read(d − 1)` is `d` samples ago
            let at = (self.lengths[k] * size - 1.0 - self.trim[k]) as f32 + wobble;
            let gain = self.gains[k] + (1.0 - self.gains[k]) * hold;
            *y = self.absorbents[k].process(self.readers[k].read(&self.lines[k], at) * gain, hold);
        }
        inside(&mut y);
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

    const SPACES: [TankSpace; 2] = [
        TankSpace { diffusers: [1.1, 1.7, 2.9, 4.3], diffusion: 0.7, lines: lines(24.0), excursion_ms: 0.35 },
        TankSpace { diffusers: [2.1, 3.3, 5.7, 8.9], diffusion: 0.62, lines: lines(88.0), excursion_ms: 0.9 },
    ];

    fn bands(seconds: f64) -> DecayBands {
        DecayBands { seconds, low: 1.0, high: 1.0, crossover_low: 250.0, crossover_high: 4000.0 }
    }

    /// Energy of the impulse response from `t0` on, over 0.3 s
    fn responses(tank: &mut Tank<2>, size: f64, until: f64, inside: impl Fn(&mut [f32; LINES])) -> Vec<f64> {
        (0..((until + 0.4) * SR) as usize)
            .map(|i| {
                let x = if i == 0 { 1.0 } else { 0.0 };
                let (o, _) = tank.process_with([x, x], size, 0.0, 0.0, &inside);
                f64::from(o[0] * o[0] + o[1] * o[1])
            })
            .collect()
    }

    /// Energy slope between `t0` and `t1`, dB/s
    fn slope(energy: &[f64], t0: f64, t1: f64) -> f64 {
        let window = |from: f64| {
            let a = (from * SR) as usize;
            // A few turns of the longest lines, so their echoes average out
            energy[a..a + (0.3 * SR) as usize].iter().sum::<f64>()
        };
        10.0 * (window(t1) / window(t0)).log10() / (t1 - t0)
    }

    #[test]
    fn every_space_falls_60_db_in_the_decay_time() {
        for space in 0..2 {
            for (seconds, size) in [(1.0, 0.5), (3.0, 1.5)] {
                let mut t = Tank::new(SR, SPACES, 1.5);
                t.set_space(space);
                t.set_decay(&bands(seconds), size);
                let s = slope(&responses(&mut t, size, 1.1 * seconds, |_| {}), 0.3 * seconds, 1.1 * seconds);
                assert!((s + 60.0 / seconds).abs() < 0.03 * 60.0 / seconds, "space {space}, {seconds} s: {s} dB/s");
            }
        }
    }

    #[test]
    fn a_trimmed_line_with_its_delay_inside_keeps_the_loop() {
        // A 300-sample delay inside line 0, its read trimmed by as much:
        // the impulse response is the plain tank's, shifted by nothing
        let mut plain = Tank::new(SR, SPACES, 1.0);
        let mut trimmed = Tank::new(SR, SPACES, 1.0);
        for t in [&mut plain, &mut trimmed] {
            t.set_decay(&bands(1.0), 1.0);
        }
        trimmed.set_trim(0, 300.0);
        let mut line = DelayLine::new(400);
        let a = responses(&mut plain, 1.0, 0.5, |_| {});
        let b: Vec<f64> = (0..a.len())
            .map(|i| {
                let x = if i == 0 { 1.0 } else { 0.0 };
                let (o, _) = trimmed.process_with([x, x], 1.0, 0.0, 0.0, |y| {
                    line.write(y[0]);
                    y[0] = line.read(300);
                });
                f64::from(o[0] * o[0] + o[1] * o[1])
            })
            .collect();
        // The output taps see the delayed line, the loop is the same length:
        // the same decay
        let (sa, sb) = (slope(&a, 0.2, 0.6), slope(&b, 0.2, 0.6));
        assert!((sa - sb).abs() < 0.02 * sa.abs(), "{sa} vs {sb}");
    }

    #[test]
    fn a_held_tank_keeps_its_energy() {
        let mut t = Tank::new(SR, SPACES, 1.0);
        t.set_decay(&bands(0.5), 1.0);
        for i in 0..4800 {
            t.process([if i < 100 { 0.5 } else { 0.0 }; 2], 1.0, 0.0, 0.0);
        }
        let level = |t: &mut Tank<2>| {
            (0..48_000).map(|_| f64::from(t.process([0.0; 2], 1.0, 0.0, 1.0).0[0]).powi(2)).sum::<f64>()
        };
        let a = level(&mut t);
        let b = level(&mut t);
        assert!((10.0 * (b / a).log10()).abs() < 0.5, "{a} then {b}");
    }
}
