//! The springs of the tank, after V. Välimäki, J. Parker and J. S. Abel,
//! "Parametric Spring Reverberation Effect" (JAES 58(7/8), 2010), and
//! J. Parker, "Efficient Dispersion Generation Structures for Spring
//! Reverb Emulation" (EURASIP JASP, 2011).
//!
//! A wave travelling along a helical spring is dispersive: below the
//! spring's transition frequency (about 4 kHz on guitar amp tanks) the
//! highs travel slower than the lows, so each echo of the driver's pulse
//! arrives as a rising chirp, and every round trip smears it further.
//! That is the spring's sound. Each spring is two feedback loops fed by
//! the same signal:
//!
//! - the low loop: a delay (the travel time of the spring, set by the
//!   tension, slowly wandering like a spring that is never quite still),
//!   then a cascade of stretched first-order all-passes
//!   `(a + z⁻ᴷ) / (1 + a·z⁻ᴷ)` whose group delay rises with frequency up
//!   to `fs / 2K` (the dispersion), then a steep low pass at the transition;
//! - the high loop ("drip"): a shorter delay and a cascade of plain
//!   first-order all-passes with a negative coefficient, high passed at
//!   the transition: the bright, falling chirps above it.
//!
//! The decay is set as a reverberation time on every delay element of
//! each loop (`z⁻¹ → λ·z⁻¹`, see `orx_dsp::reverb`), the all-pass stages
//! included, so every mode falls by 60 dB in that time whatever its group
//! delay; the high loop decays faster, as on a real tank.
//!
//! The all-pass cascades are a chain of dependent operations, so their
//! cost is the latency of that chain, not its arithmetic: the springs are
//! lanes of one vector, and the high loop's stages run in the same pass
//! as the low loop's, so three springs cost about what one does.

use orx_dsp::alloc;
use orx_dsp::delay::DelayLine;
use orx_dsp::filter::Shape;
use orx_dsp::filter::svf::{Svf, SvfCoeffs};
use orx_dsp::noise::Rng;
use orx_dsp::reverb::loop_gain;

/// Springs of the tank
pub(crate) const SPRINGS: usize = 3;
/// Lanes of the vectors (springs, padded)
const LANES: usize = 4;
type Lanes = [f32; LANES];

/// Transition frequency the stretch factor aims at, Hz
const TRANSITION_HZ: f64 = 4200.0;
/// Stretched all-passes of the low loop
pub(crate) const LOW_STAGES: usize = 64;
/// All-passes of the high loop (at most `LOW_STAGES`)
const HIGH_STAGES: usize = 32;
/// Coefficient of the high loop's all-passes
const HIGH_COEFF: f32 = -0.6;
/// The high loop's delay as a fraction of the low loop's
const HIGH_DELAY: f64 = 0.73;
/// The high loop's reverberation time as a fraction of the low loop's
pub(crate) const HIGH_DECAY: f64 = 0.6;
/// Wander of the delay, as a fraction of it
const WANDER: f64 = 0.0015;
/// A new wander target every this many samples (at 48 kHz: 21 ms)
const WANDER_PERIOD: u32 = 1024;
/// Low pass of the wander (smooth motion), Hz
const WANDER_HZ: f64 = 2.0;

/// One all-pass stage `(a + λᴷ·z⁻ᴷ) / (1 + a·λᴷ·z⁻ᴷ)` on every lane, its
/// delayed state in `slot`, `loss = λᴷ` (Schroeder form with g = −a:
/// w = x − a·d, y = d + a·w). The output is written
/// `y = a·x + (1 − a²)·d`, with `b = 1 − a²`: w and y then both depend on
/// `x` by one product and one sum, side by side, which halves the chain
/// of dependent operations through the cascade.
#[inline(always)]
fn stage(slot: &mut Lanes, x: &mut Lanes, a: &Lanes, b: &Lanes, loss: f32) {
    for l in 0..LANES {
        let d = slot[l] * loss;
        slot[l] = x[l] - a[l] * d;
        x[l] = a[l] * x[l] + b[l] * d;
    }
}

/// One sample through the low loop's cascade (phase `pos` of its stretched
/// stages) and the high loop's, a stage of each in turn. Kept out of line
/// so the compiler keeps the lanes in vector registers.
#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn cascades(
    low: &mut [Lanes],
    high: &mut [Lanes],
    k: usize,
    pos: usize,
    low_in: &mut Lanes,
    high_in: &mut Lanes,
    (coeffs, spans_): (&Lanes, &Lanes),
    (low_loss, high_loss): (f32, f32),
) {
    let high_coeffs = [HIGH_COEFF; LANES];
    let high_spans = spans(&high_coeffs);
    // In registers through the loop, not read back from memory each stage
    let (mut x, mut y) = (*low_in, *high_in);
    let mut highs = high.iter_mut();
    for slot in low.chunks_exact_mut(k).filter_map(|c| c.get_mut(pos)) {
        stage(slot, &mut x, coeffs, spans_, low_loss);
        if let Some(slot) = highs.next() {
            stage(slot, &mut y, &high_coeffs, &high_spans, high_loss);
        }
    }
    (*low_in, *high_in) = (x, y);
}

/// `1 − a²` on every lane
fn spans(a: &Lanes) -> Lanes {
    a.map(|a| 1.0 - a * a)
}

/// What a spring needs each control period
#[derive(Debug, Clone, Copy)]
pub(crate) struct Setting {
    /// Travel time of the low loop, samples
    pub(crate) delay: f64,
    /// Coefficient of the stretched all-passes (dispersion)
    pub(crate) coeff: f32,
}

/// The slow random wander of a spring's delay
#[derive(Debug, Clone)]
struct Wander {
    rng: Rng,
    seed: u32,
    value: f64,
    target: f64,
    count: u32,
}

impl Wander {
    fn new(seed: u32) -> Self {
        Self { rng: Rng::new(seed), seed, value: 0.0, target: 0.0, count: 0 }
    }

    fn reset(&mut self) {
        *self = Self::new(self.seed);
    }

    #[inline]
    fn next(&mut self, coeff: f64) -> f64 {
        if self.count == 0 {
            self.target = f64::from(self.rng.bipolar());
            self.count = WANDER_PERIOD;
        }
        self.count -= 1;
        self.value += (self.target - self.value) * coeff;
        self.value
    }
}

/// One spring's lines and filters (its cascades are lanes of the tank's)
struct Lines {
    low: DelayLine,
    high: DelayLine,
    low_pass: [Svf; 2],
    high_pass: Svf,
    low_back: f32,
    high_back: f32,
    delay: f64,
    wander: Wander,
}

impl Lines {
    fn reset(&mut self) {
        self.low.reset();
        self.high.reset();
        for f in self.low_pass.iter_mut() {
            f.reset();
        }
        self.high_pass.reset();
        self.low_back = 0.0;
        self.high_back = 0.0;
        self.wander.reset();
    }
}

/// The springs
pub(crate) struct Tank {
    sample_rate: f64,
    springs: [Lines; SPRINGS],
    /// Low loop cascade: stage `m`, phase `p` at `low[m·k + p]`
    low: Box<[Lanes]>,
    k: usize,
    pos: usize,
    /// High loop cascade, one sample per stage
    high: Box<[Lanes]>,
    coeffs: Lanes,
    /// `1 − a²` of `coeffs`
    spans: Lanes,
    /// Losses of this control period
    seconds: f64,
    low_stage_loss: f32,
    high_stage_loss: f32,
    low_delay_loss: [f32; SPRINGS],
    high_delay_loss: [f32; SPRINGS],
    wander_coeff: f64,
}

impl Tank {
    /// Springs for delays up to `longest` samples, their random wanders
    /// from `seeds`
    pub(crate) fn new(sample_rate: f64, longest: f64, seeds: [u32; SPRINGS]) -> Self {
        let k = stretch(sample_rate);
        let transition = sample_rate / (2.0 * k as f64);
        let room = (longest * (1.0 + 2.0 * WANDER)).ceil() as usize + 8;
        let q = [0.541_196, 1.306_563];
        let springs = seeds.map(|seed| Lines {
            low: DelayLine::new(room),
            high: DelayLine::new(room),
            low_pass: q.map(|q| Svf::new(SvfCoeffs::new(Shape::Lowpass, sample_rate, 0.9 * transition, q, 0.0))),
            high_pass: Svf::new(SvfCoeffs::new(
                Shape::Highpass,
                sample_rate,
                transition,
                core::f64::consts::FRAC_1_SQRT_2,
                0.0,
            )),
            low_back: 0.0,
            high_back: 0.0,
            delay: longest,
            wander: Wander::new(seed),
        });
        let mut t = Self {
            sample_rate,
            springs,
            low: alloc::filled(LOW_STAGES * k),
            k,
            pos: 0,
            high: alloc::filled(HIGH_STAGES),
            coeffs: [0.6; LANES],
            spans: spans(&[0.6; LANES]),
            seconds: 1.0,
            low_stage_loss: 0.0,
            high_stage_loss: 0.0,
            low_delay_loss: [0.0; SPRINGS],
            high_delay_loss: [0.0; SPRINGS],
            wander_coeff: 1.0 - (-core::f64::consts::TAU * WANDER_HZ / sample_rate).exp(),
        };
        t.reset();
        t
    }

    pub(crate) fn reset(&mut self) {
        for s in 0..SPRINGS {
            self.reset_spring(s);
        }
        self.pos = 0;
    }

    /// Empty one spring
    pub(crate) fn reset_spring(&mut self, s: usize) {
        if let Some(lines) = self.springs.get_mut(s) {
            lines.reset();
        }
        for v in self.low.iter_mut().chain(self.high.iter_mut()) {
            if let Some(x) = v.get_mut(s) {
                *x = 0.0;
            }
        }
    }

    /// Longest time a sound stays in a spring before it is written into
    /// a delay line again (the line, then the cascade), samples: after
    /// this long without anything above silence written, the springs are
    /// silent
    pub(crate) fn reach(&self) -> usize {
        self.springs.iter().map(|s| s.low.max_delay()).max().unwrap_or(0) + LOW_STAGES * self.k + 8
    }

    /// The decay, for this control period
    pub(crate) fn set_decay(&mut self, seconds: f64) {
        let sr = self.sample_rate;
        self.seconds = seconds;
        self.low_stage_loss = loop_gain(self.k as f64, sr, seconds) as f32;
        self.high_stage_loss = loop_gain(1.0, sr, seconds * HIGH_DECAY) as f32;
    }

    /// One spring's travel time and dispersion, for this control period
    /// (after [`Tank::set_decay`])
    pub(crate) fn set(&mut self, s: usize, setting: Setting) {
        let sr = self.sample_rate;
        let seconds = self.seconds;
        if let (Some(lines), Some(c), Some(b), Some(low), Some(high)) = (
            self.springs.get_mut(s),
            self.coeffs.get_mut(s),
            self.spans.get_mut(s),
            self.low_delay_loss.get_mut(s),
            self.high_delay_loss.get_mut(s),
        ) {
            lines.delay = setting.delay;
            *c = setting.coeff;
            *b = 1.0 - setting.coeff * setting.coeff;
            *low = loop_gain(setting.delay, sr, seconds) as f32;
            *high = loop_gain(setting.delay * HIGH_DELAY, sr, seconds * HIGH_DECAY) as f32;
        }
    }

    /// One sample of input into the springs that are `on`. Returns each
    /// spring's low and high loop outputs and the largest value stored.
    #[inline]
    pub(crate) fn process(&mut self, x: f32, on: [bool; SPRINGS]) -> ([f32; SPRINGS], [f32; SPRINGS], f32) {
        let mut low_in = [0.0f32; LANES];
        let mut high_in = [0.0f32; LANES];
        let mut peak = 0.0f32;
        let coeff = self.wander_coeff;
        for (k, s) in self.springs.iter_mut().enumerate() {
            if !on[k] {
                continue;
            }
            let delay = s.delay * (1.0 + WANDER * s.wander.next(coeff));
            // Read before the write: `read(d − 1)` is `d` samples ago
            let into = x + s.low_back;
            low_in[k] = s.low.read_hermite((delay - 1.0) as f32) * self.low_delay_loss[k];
            s.low.write(into);
            let into_high = x + s.high_back;
            high_in[k] = s.high.read_hermite((delay * HIGH_DELAY - 1.0) as f32) * self.high_delay_loss[k];
            s.high.write(into_high);
            peak = peak.max(into.abs()).max(into_high.abs());
        }

        // Both cascades in one pass: two independent chains
        let (k, pos) = (self.k, self.pos);
        let losses = (self.low_stage_loss, self.high_stage_loss);
        cascades(&mut self.low, &mut self.high, k, pos, &mut low_in, &mut high_in, (&self.coeffs, &self.spans), losses);
        self.pos = if pos + 1 >= k { 0 } else { pos + 1 };

        let mut low = [0.0f32; SPRINGS];
        let mut high = [0.0f32; SPRINGS];
        for (k, s) in self.springs.iter_mut().enumerate() {
            if !on[k] {
                continue;
            }
            let [a, b] = &mut s.low_pass;
            low[k] = b.process(a.process(low_in[k]));
            s.low_back = low[k];
            high[k] = s.high_pass.process(high_in[k]);
            s.high_back = high[k];
        }
        (low, high, peak)
    }
}

/// Stretch factor `K` of the low loop's all-passes for a sample rate: the
/// dispersion reaches up to `fs / 2K`, near the transition frequency
pub(crate) fn stretch(sample_rate: f64) -> usize {
    (sample_rate / (2.0 * TRANSITION_HZ)).round().max(1.0) as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f64 = 48_000.0;

    fn tank(seconds: f64, coeff: f32) -> Tank {
        let mut t = Tank::new(SR, 0.06 * SR, [7, 8, 9]);
        t.set_decay(seconds);
        for s in 0..SPRINGS {
            t.set(s, Setting { delay: 0.045 * SR, coeff });
        }
        t
    }

    /// The low cascade alone: no delay loss, no feedback (the line is
    /// only read once its delay has passed)
    fn cascade(t: &mut Tank, x: f32, a: f32) -> f32 {
        let mut v = [x, 0.0, 0.0, 0.0];
        let (k, pos) = (t.k, t.pos);
        for m in 0..LOW_STAGES {
            if let Some(slot) = t.low.get_mut(m * k + pos) {
                stage(slot, &mut v, &[a; LANES], &spans(&[a; LANES]), 1.0);
            }
        }
        t.pos = if pos + 1 >= k { 0 } else { pos + 1 };
        v[0]
    }

    #[test]
    fn the_cascade_is_an_all_pass() {
        // Energy in = energy out, whatever the coefficient
        for a in [0.5f32, 0.72] {
            let mut t = tank(1.0, a);
            let mut energy = 0.0f64;
            for i in 0..(SR as usize) {
                let y = cascade(&mut t, if i == 0 { 1.0 } else { 0.0 }, a);
                energy += f64::from(y) * f64::from(y);
            }
            assert!((energy - 1.0).abs() < 1e-3, "{a}: {energy}");
        }
    }

    #[test]
    fn highs_arrive_after_lows() {
        // The first echo is a rising chirp: a 3 kHz component arrives
        // later than a 300 Hz one. Group delay of a stage,
        // K·(1 − a²) / (1 + 2a·cos Kω + a²): 1.3 samples at 300 Hz, 6.9 at
        // 3 kHz (K = 6 at 48 kHz), so 7.4 ms apart after 64 stages
        let arrival = |hz: f64| {
            let mut t = tank(1.0, 0.65);
            let n = (0.2 * SR) as usize;
            let mut best = (0, 0.0f64);
            // A short tone burst; where its envelope peaks after the cascade
            let burst = (0.01 * SR) as usize;
            let mut env = 0.0f64;
            for i in 0..n {
                let x = if i < burst {
                    let w = 0.5 - 0.5 * (core::f64::consts::TAU * i as f64 / burst as f64).cos();
                    (w * (core::f64::consts::TAU * hz * i as f64 / SR).sin()) as f32
                } else {
                    0.0
                };
                let y = cascade(&mut t, x, 0.65);
                env = env * 0.995 + f64::from(y).powi(2);
                if env > best.1 {
                    best = (i, env);
                }
            }
            best.0
        };
        let (low, high) = (arrival(300.0), arrival(3000.0));
        let apart = (high - low) as f64 / SR;
        assert!((apart - 0.0074).abs() < 0.001, "300 Hz at {low}, 3 kHz at {high}");
    }

    #[test]
    fn a_spring_falls_60_db_in_the_decay_time() {
        for seconds in [1.0, 3.0] {
            let mut t = tank(seconds, 0.65);
            let n = (seconds * 1.4 * SR) as usize;
            let mut energy = Vec::with_capacity(n);
            for i in 0..n {
                let (l, _, _) = t.process(if i == 0 { 1.0 } else { 0.0 }, [true, false, false]);
                energy.push(f64::from(l[0]) * f64::from(l[0]));
            }
            let window = |from: f64| {
                let a = (from * SR) as usize;
                energy[a..a + (0.15 * SR) as usize].iter().sum::<f64>()
            };
            let (t0, t1) = (0.3 * seconds, 1.15 * seconds);
            let slope = 10.0 * (window(t1) / window(t0)).log10() / (t1 - t0);
            // The low pass in the loop takes a little more from the highs:
            // measured over the whole band, within 6 %
            assert!((slope + 60.0 / seconds).abs() < 0.06 * 60.0 / seconds, "{seconds} s: {slope} dB/s");
        }
    }

    #[test]
    fn springs_are_independent_lanes() {
        // A spring alone sounds the same whether the others play or not
        let run = |on: [bool; SPRINGS]| {
            let mut t = tank(1.5, 0.6);
            t.set(1, Setting { delay: 0.03 * SR, coeff: 0.7 });
            (0..9600).map(|i| t.process(if i < 50 { 0.3 } else { 0.0 }, on).0[0]).collect::<Vec<_>>()
        };
        assert_eq!(run([true, false, false]), run([true, true, true]));
    }
}
