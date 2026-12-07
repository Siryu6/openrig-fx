//! The reverb both plugins play: pre-delay, the shared eight-line tank,
//! with OR Shimmer's pitch shifters inside its loop, the low cut on the
//! reverb and the mix.

use crate::info::{LOW_CUT_OFF, MAX_PREDELAY_MS};
use orx_dsp::Smoother;
use orx_dsp::delay::DelayLine;
use orx_dsp::fdn::{LINES, Tank, TankSpace, lines};
use orx_dsp::filter::Shape;
use orx_dsp::filter::svf::{Svf, SvfCoeffs};
use orx_dsp::pitch::{self, Shifter};
use orx_dsp::reader::{Motion, Reader};
use orx_dsp::reverb::{DecayBands, SILENCE, mix_gains};
use orx_dsp::xfade::{Fade, equal_power};
use orx_plugin::{Context, Param, PluginInfo, PortKind};

/// Decay and filter coefficients follow their controls on this grid of
/// samples (counted by the plugin, so the output does not depend on the
/// block size)
const CONTROL_PERIOD: u32 = 16;
/// The low cut turns on and off over this time
const SWITCH_MS: f64 = 20.0;
/// Level of the reverb, so the default sits with the other reverbs
const LATE_GAIN: f32 = 0.36;
/// The decay bands around the mids: the lows keep the mid decay, the
/// highs take Tone's multiple above this frequency
const CROSSOVER_LOW: f64 = 250.0;
const CROSSOVER_HIGH: f64 = 3500.0;

/// The space: between OR Hall's hall and its cathedral, diffused a little
/// more, so the tail is a smooth wash rather than a room
pub(crate) const SPACE: TankSpace =
    TankSpace { diffusers: [1.9, 2.9, 5.1, 7.7], diffusion: 0.68, lines: lines(66.0), excursion_ms: 0.8 };

/// Lines whose recirculation goes through a shifter: lines 0 and 1, one
/// fed by each side. The Householder mix sends every line into them, so
/// the whole tail passes through the shifters within a few turns.
pub(crate) const SHIFTED: usize = 2;
/// The shifters run in their long mode: whole-period splices down to
/// 36 Hz, 12 ms crossfades. Their latency only lengthens the loop, and
/// the lines they sit in are shortened by as much.
const SHIFT_MODE: pitch::Mode = pitch::QUALITY;
/// Band the shifters get: a high pass, so an octave down does not pile up
/// rumble, and an eighth-order low pass at a fifth of the sample rate, so
/// an octave up stays below the Nyquist frequency (the read head does not
/// filter)
const BAND_LOW_HZ: f64 = 80.0;
const BAND_HIGH: f64 = 0.2;
/// Butterworth sections of the eighth-order low pass: what an octave up
/// would fold back is 75 dB down by 0.375 of the sample rate
const BAND_Q: [f64; 4] = [0.509_795_6, 0.601_344_9, 0.899_976_2, 2.562_915_4];
/// The shifted signal never goes above this level inside the loop: a
/// safety net that a played guitar never reaches (the loop loses energy
/// on every pass)
const LIMIT: f32 = 2.0;
const LIMIT_RELEASE_MS: f64 = 100.0;
/// A change of interval glides at this many seconds per octave
const GLIDE_S_PER_OCTAVE: f64 = 0.1;

fn param(info: &PluginInfo, symbol: &str) -> (usize, Param) {
    let i = info.port_index(symbol).unwrap_or(usize::MAX);
    match info.ports.get(i).map(|p| p.kind) {
        Some(PortKind::Param(p)) => (i, p),
        _ => (i, Param::float(0.0, 0.0, 1.0)),
    }
}

/// One shifted line
struct Shift {
    shifter: Shifter,
    /// The line itself, delayed as much as the shifter's output
    dry: DelayLine,
    high_pass: Svf,
    low_pass: [Svf; 4],
}

/// The pitch shifters in the tank's loop (OR Shimmer)
pub(crate) struct ShimmerLoop {
    ix: [usize; 2],
    shifts: [Shift; SHIFTED],
    latency: usize,
    /// Share of the shifted lines' recirculation that is shifted, 0 to 1
    amount: Smoother,
    /// Interval now and the one it glides to, semitones; the glide per
    /// sample; the pitch ratio
    semis: f64,
    target: f64,
    step: f64,
    ratio: f64,
    /// Peak of the shifted signal and its release per sample
    peak: f32,
    release: f32,
}

impl ShimmerLoop {
    fn new(info: &PluginInfo, sample_rate: f64) -> Self {
        let (amount, a) = param(info, "shimmer");
        let (interval, i) = param(info, "interval");
        let q = core::f64::consts::FRAC_1_SQRT_2;
        let hp = SvfCoeffs::new(Shape::Highpass, sample_rate, BAND_LOW_HZ, q, 0.0);
        let lp = BAND_Q.map(|q| SvfCoeffs::new(Shape::Lowpass, sample_rate, BAND_HIGH * sample_rate, q, 0.0));
        let shifter = Shifter::new(sample_rate, SHIFT_MODE);
        let latency = shifter.latency();
        let semis = f64::from(i.default);
        let mut s = Self {
            ix: [amount, interval],
            shifts: core::array::from_fn(|_| Shift {
                shifter: Shifter::new(sample_rate, SHIFT_MODE),
                dry: DelayLine::new(latency + 1),
                high_pass: Svf::new(hp),
                low_pass: lp.map(Svf::new),
            }),
            latency,
            amount: Smoother::new(a.smoothing, sample_rate as f32, 0.01 * a.default),
            semis,
            target: semis,
            step: 0.0,
            ratio: (semis / 12.0).exp2(),
            peak: 0.0,
            release: (-1.0 / (LIMIT_RELEASE_MS * 0.001 * sample_rate)).exp() as f32,
        };
        s.reset();
        s
    }

    fn reset(&mut self) {
        for s in self.shifts.iter_mut() {
            s.shifter.reset();
            s.dry.reset();
            s.high_pass.reset();
            for f in s.low_pass.iter_mut() {
                f.reset();
            }
        }
        self.peak = 0.0;
    }

    /// Samples the shifted lines are delayed by
    fn latency(&self) -> usize {
        self.latency
    }

    /// Longest the shifters hold a sound, samples
    fn reach(sample_rate: f64) -> usize {
        let ms = SHIFT_MODE.delay_ms + pitch::MAX_PERIOD_MS + SHIFT_MODE.crossfade_ms;
        (ms * 0.001 * sample_rate).ceil() as usize + 8
    }

    fn begin(&mut self, ctx: &Context<'_>, fresh: bool, sample_rate: f64) {
        let amount = 0.01 * ctx.params.get(self.ix[0]);
        let semis = f64::from(ctx.params.get(self.ix[1]));
        if fresh {
            self.amount.reset(amount);
            self.semis = semis;
            self.target = semis;
            self.ratio = (semis / 12.0).exp2();
        } else {
            self.amount.set_target(amount);
            if semis != self.target {
                self.target = semis;
                let samples = (GLIDE_S_PER_OCTAVE * (semis - self.semis).abs() / 12.0 * sample_rate).max(1.0);
                self.step = (semis - self.semis).abs() / samples;
            }
        }
    }

    /// The shifted lines' outputs, inside the loop
    #[inline]
    fn process(&mut self, y: &mut [f32; LINES]) {
        if self.semis != self.target {
            let d = self.target - self.semis;
            self.semis = if d.abs() <= self.step { self.target } else { self.semis + self.step.copysign(d) };
            self.ratio = (self.semis / 12.0).exp2();
        }
        // Equal power: what is shifted is a different pitch, so the two
        // parts add as powers and the line keeps its energy; 0 % is the
        // plain line
        let a = self.amount.next();
        let (keep, shift) = if a > 0.0 { equal_power(a) } else { (1.0, 0.0) };
        let mut shifted = [0.0f32; SHIFTED];
        let mut peak = 0.0f32;
        for (k, (s, v)) in self.shifts.iter_mut().zip(shifted.iter_mut()).enumerate() {
            let x = y[k];
            let band = s.low_pass.iter_mut().fold(s.high_pass.process(x), |v, f| f.process(v));
            *v = s.shifter.process(band, self.ratio).0;
            peak = peak.max(v.abs());
            s.dry.write(x);
            y[k] = s.dry.read(self.latency);
        }
        self.peak = if peak > self.peak { peak } else { self.peak * self.release };
        let limit = if self.peak > LIMIT { LIMIT / self.peak } else { 1.0 };
        if shift > 0.0 {
            for (y, v) in y.iter_mut().zip(shifted) {
                *y = keep * *y + shift * limit * v;
            }
        }
    }
}

/// The reverb
pub(crate) struct Engine {
    /// Ports: decay, tone, low cut, modulation, mix, pre-delay
    ix: [usize; 6],
    sample_rate: f64,
    tank: Tank<1>,
    predelay: [DelayLine; 2],
    /// Read heads of the pre-delay lines: a change crossfades
    heads: Reader,
    /// Pre-delay asked for, samples
    predelay_target: f64,
    low_cut: [Svf; 2],
    low_cut_on: Fade,
    /// decay, tone and low cut (at the control rate), then modulation
    /// and mix (per sample, as factors)
    smoothers: [Smoother; 5],
    shimmer: Option<ShimmerLoop>,
    /// Samples to the next coefficient update
    control: u32,
    /// Samples since anything above silence went into or through the tank
    quiet: u64,
}

impl Engine {
    /// The reverb of `info`, with the shimmer loop when it has a
    /// `shimmer` port
    pub(crate) fn new(info: &PluginInfo, sample_rate: f64) -> Self {
        let ports = ["decay", "tone", "low_cut", "modulation", "mix", "predelay"].map(|s| param(info, s));
        let sr = sample_rate;
        let smoothers = core::array::from_fn(|k| {
            let p = ports[k].1;
            let scale = if k >= 3 { 0.01 } else { 1.0 };
            Smoother::new(p.smoothing, sr as f32, p.default * scale)
        });
        let length = (f64::from(MAX_PREDELAY_MS) * 0.001 * sr).ceil() as usize + 8;
        let shimmer = info.port_index("shimmer").map(|_| ShimmerLoop::new(info, sr));
        let mut tank = Tank::new(sr, [SPACE], 1.0);
        if let Some(s) = &shimmer {
            for k in 0..SHIFTED {
                tank.set_trim(k, s.latency() as f64);
            }
        }
        let low_pass = SvfCoeffs::lowpass(sr, 10_000.0);
        let mut e = Self {
            ix: ports.map(|p| p.0),
            sample_rate: sr,
            tank,
            predelay: [DelayLine::new(length), DelayLine::new(length)],
            // Read before the write by a cubic interpolator: two samples
            // are the shortest delay
            heads: Reader::new(sr, 2.0, length as f64 - 4.0),
            predelay_target: 2.0,
            low_cut: [Svf::new(low_pass); 2],
            low_cut_on: Fade::new((SWITCH_MS * 0.001 * sr) as usize, false),
            smoothers,
            shimmer,
            control: 0,
            quiet: u64::MAX,
        };
        e.reset();
        e
    }

    pub(crate) fn reset(&mut self) {
        self.tank.reset();
        for l in self.predelay.iter_mut() {
            l.reset();
        }
        for f in self.low_cut.iter_mut() {
            f.reset();
        }
        if let Some(s) = &mut self.shimmer {
            s.reset();
        }
        self.control = 0;
        self.quiet = u64::MAX;
    }

    /// Something may still come out of the reverb
    pub(crate) fn is_ringing(&self) -> bool {
        let shifters = if self.shimmer.is_some() { ShimmerLoop::reach(self.sample_rate) } else { 0 };
        (self.quiet as f64) < self.heads.longest() + (self.tank.reach() + shifters) as f64 + 8.0
    }

    /// Read the controls at the start of a block (`fresh`: snap to them)
    pub(crate) fn begin(&mut self, ctx: &Context<'_>, fresh: bool) {
        let [decay, tone, low_cut, modulation, mix, predelay] = self.ix.map(|i| ctx.params.get(i));
        let targets = [decay, tone, low_cut, 0.01 * modulation, 0.01 * mix];
        for (s, t) in self.smoothers.iter_mut().zip(targets) {
            if fresh {
                s.reset(t);
            } else {
                s.set_target(t);
            }
        }
        self.low_cut_on.set(low_cut > LOW_CUT_OFF);
        self.predelay_target = 2.0 + f64::from(predelay) * 0.001 * self.sample_rate;
        let sr = self.sample_rate;
        if let Some(s) = &mut self.shimmer {
            s.begin(ctx, fresh, sr);
        }
        if fresh {
            self.low_cut_on.finish();
            self.heads.snap(self.predelay_target);
            self.control = 0;
        }
    }

    /// Advance the control-rate smoothers by a period and set the
    /// coefficients
    fn update_controls(&mut self) {
        let sr = self.sample_rate;
        let [seconds, high, cut] = core::array::from_fn(|k| f64::from(self.smoothers[k].skip(CONTROL_PERIOD as usize)));
        let bands =
            DecayBands { seconds, low: 1.0, high, crossover_low: CROSSOVER_LOW, crossover_high: CROSSOVER_HIGH };
        self.tank.set_decay(&bands, 1.0);
        let c = SvfCoeffs::new(Shape::Highpass, sr, cut, core::f64::consts::FRAC_1_SQRT_2, 0.0);
        for f in self.low_cut.iter_mut() {
            f.set(c);
        }
    }

    /// One frame: `x` in, `feed` the gain into the reverb, `dry` the gain
    /// of the dry signal (before the mix)
    #[inline]
    pub(crate) fn frame(&mut self, x: [f32; 2], feed: f32, dry: f32) -> [f32; 2] {
        if self.control == 0 {
            self.update_controls();
            self.control = CONTROL_PERIOD;
        }
        self.control -= 1;
        let depth = self.smoothers[3].next();
        let (dry_gain, wet_gain) = mix_gains(self.smoothers[4].next());
        self.heads.step(self.predelay_target, Motion::Jump);
        let low_on = self.low_cut_on.next();

        let into = [0, 1].map(|c| self.heads.read(&self.predelay[c], 0.0));
        let fed = x.map(|v| v * feed);
        for (line, v) in self.predelay.iter_mut().zip(fed) {
            line.write(v);
        }
        let shimmer = &mut self.shimmer;
        let (late, written) = self.tank.process_with(into, 1.0, depth, 0.0, |y| {
            if let Some(s) = shimmer {
                s.process(y);
            }
        });
        let loud = written.max(fed[0].abs()).max(fed[1].abs()) > SILENCE;
        self.quiet = if loud { 0 } else { self.quiet.saturating_add(1) };

        [0, 1].map(|c| {
            let mut v = LATE_GAIN * late[c];
            let lc = self.low_cut[c].process(v);
            v += (lc - v) * low_on;
            dry_gain * dry * x[c] + wet_gain * v
        })
    }
}
