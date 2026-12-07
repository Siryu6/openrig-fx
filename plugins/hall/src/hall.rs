//! The plugin around the late reverb: pre-delay, the early reflections,
//! the change of space, size, freeze, the filters on the reverb and the
//! mix.

use crate::info::{HALL, HIGH_CUT_OFF, LOW_CUT_OFF, MAX_PREDELAY_MS};
use crate::space::{MAX_SIZE, SPACES, TANKS, TAPS, longest_tap_ms};
use orx_dsp::Smoother;
use orx_dsp::delay::DelayLine;
use orx_dsp::fdn::Tank;
use orx_dsp::filter::Shape;
use orx_dsp::filter::svf::{Svf, SvfCoeffs};
use orx_dsp::reader::{Motion, Reader};
use orx_dsp::reverb::{DecayBands, SILENCE, mix_gains};
use orx_dsp::xfade::Fade;
use orx_plugin::{Config, Context, Param, Plugin, PluginInfo, PortKind};

/// Decay and filter coefficients follow their controls on this grid of
/// samples (counted by the plugin, so the output does not depend on the
/// block size)
const CONTROL_PERIOD: u32 = 16;
/// Filter on/off changes crossfade over this time
const SWITCH_MS: f64 = 20.0;
/// Freeze engages and releases over this time
const FREEZE_MS: f64 = 60.0;
/// A change of space fades the reverb out, then in, over this time each
const SPACE_FADE_MS: f64 = 25.0;
/// Size glides through a one-pole of this time constant after its
/// linear ramp, so the read heads speed up and slow down smoothly
const SIZE_EASE_MS: f64 = 120.0;
/// Level of the early reflections at 100 %
const EARLY_GAIN: f32 = 0.55;
/// Level of the late reverb, so the default sits with the other reverbs
const LATE_GAIN: f32 = 0.5;

#[derive(Debug, Clone, Copy)]
struct Ix {
    mode: usize,
    size: usize,
    predelay: usize,
    decay: usize,
    low_decay: usize,
    high_decay: usize,
    crossover_low: usize,
    crossover_high: usize,
    early: usize,
    modulation: usize,
    low_cut: usize,
    high_cut: usize,
    mix: usize,
    freeze: usize,
}

impl Ix {
    fn of(info: &PluginInfo) -> Self {
        let i = |s: &str| info.port_index(s).unwrap_or(usize::MAX);
        Self {
            mode: i("mode"),
            size: i("size"),
            predelay: i("predelay"),
            decay: i("decay"),
            low_decay: i("low_decay"),
            high_decay: i("high_decay"),
            crossover_low: i("crossover_low"),
            crossover_high: i("crossover_high"),
            early: i("early"),
            modulation: i("modulation"),
            low_cut: i("low_cut"),
            high_cut: i("high_cut"),
            mix: i("mix"),
            freeze: i("freeze"),
        }
    }
}

fn param(info: &PluginInfo, index: usize) -> Param {
    match info.ports.get(index).map(|p| p.kind) {
        Some(PortKind::Param(p)) => p,
        _ => Param::float(0.0, 0.0, 1.0),
    }
}

/// Smoothed controls, in the order they are read from the ports
const SMOOTHED: usize = 11;
/// The first control-rate one among them
const CONTROL_RATE: usize = 4;

/// The early reflections of a space at a sample rate, size 100 %: delay
/// (samples), gain, source side, for each output side
type Taps = [[(f32, f32, usize); TAPS]; 2];

fn taps(space: usize, sample_rate: f64) -> Taps {
    let s = &SPACES[space.min(SPACES.len() - 1)];
    let ms = sample_rate * 0.001;
    [0, 1].map(|side| {
        let stretch = if side == 0 { 1.0 } else { s.right_stretch };
        s.taps.map(|(t, g, cross)| ((t * stretch * ms) as f32, g, if cross { side ^ 1 } else { side }))
    })
}

/// OR Hall
pub struct Hall {
    ix: Ix,
    sample_rate: f64,
    tank: Tank<3>,
    predelay: [DelayLine; 2],
    /// Read heads of the pre-delay lines: a change crossfades
    predelay_heads: Reader,
    /// Early reflections of the space in use
    taps: Taps,
    /// Start of the late reverb after the pre-delay, samples at 100 %
    late: f32,
    /// Output level of the space
    level: f32,
    /// Size after the ease (a factor), and the ease's coefficient
    size: f32,
    size_ease: f32,
    /// The space in use and the one asked for
    space: usize,
    wanted: usize,
    /// Level of the reverb through a change of space, and its step
    space_gain: f32,
    space_step: f32,
    low_cut: [Svf; 2],
    high_cut: [Svf; 2],
    /// size (factor), modulation, early, mix, then the control-rate ones:
    /// decay, low and high decay, crossovers, low and high cut
    smoothers: [Smoother; SMOOTHED],
    low_cut_on: Fade,
    high_cut_on: Fade,
    freeze: Fade,
    /// Samples to the next coefficient update
    control: u32,
    /// Samples since anything above silence went into or through the hall
    quiet: u64,
    /// Smoothers snap to the parameters on the next block
    fresh: bool,
}

impl Hall {
    fn ports(ix: Ix) -> [usize; SMOOTHED] {
        [
            ix.size,
            ix.modulation,
            ix.early,
            ix.mix,
            ix.decay,
            ix.low_decay,
            ix.high_decay,
            ix.crossover_low,
            ix.crossover_high,
            ix.low_cut,
            ix.high_cut,
        ]
    }

    /// Targets of the smoothers, in their units
    fn targets(&self, ctx: &Context<'_>) -> [f32; SMOOTHED] {
        let mut t = Self::ports(self.ix).map(|i| ctx.params.get(i));
        for v in t.iter_mut().take(CONTROL_RATE) {
            *v *= 0.01;
        }
        t
    }

    /// Advance the control-rate smoothers by a period and set the
    /// coefficients
    fn update_controls(&mut self, size: f64) {
        let sr = self.sample_rate;
        let [seconds, low, high, crossover_low, crossover_high, low_cut, high_cut] =
            core::array::from_fn(|k| f64::from(self.smoothers[CONTROL_RATE + k].skip(CONTROL_PERIOD as usize)));
        self.tank.set_decay(&DecayBands { seconds, low, high, crossover_low, crossover_high }, size);
        let q = core::f64::consts::FRAC_1_SQRT_2;
        let lc = SvfCoeffs::new(Shape::Highpass, sr, low_cut, q, 0.0);
        let hc = SvfCoeffs::lowpass(sr, high_cut);
        for (l, h) in self.low_cut.iter_mut().zip(self.high_cut.iter_mut()) {
            l.set(lc);
            h.set(hc);
        }
    }

    /// Use space `index` (the tank is emptied)
    fn set_space(&mut self, index: usize) {
        let index = index.min(SPACES.len() - 1);
        self.space = index;
        self.tank.reset();
        self.tank.set_space(index);
        self.taps = taps(index, self.sample_rate);
        self.late = (SPACES[index].late_ms * 0.001 * self.sample_rate) as f32;
        self.level = SPACES[index].level;
        // The new lines need their gains now
        self.control = 0;
    }

    fn wanted(&self, ctx: &Context<'_>) -> usize {
        (ctx.params.get(self.ix.mode).round().max(0.0) as usize).min(SPACES.len() - 1)
    }
}

impl Plugin for Hall {
    const INFO: &'static PluginInfo = &HALL;
    const TRAILS: bool = true;

    fn new(config: &Config) -> Self {
        let info = Self::INFO;
        let ix = Ix::of(info);
        let sr = config.sample_rate;
        let ports = Self::ports(ix);
        let smoothers = core::array::from_fn(|k| {
            let p = param(info, ports[k]);
            // The per-sample ones are percentages, used as factors
            let scale = if k < CONTROL_RATE { 0.01 } else { 1.0 };
            Smoother::new(p.smoothing, sr as f32, p.default * scale)
        });
        let predelay = (f64::from(MAX_PREDELAY_MS) * 0.001 * sr).ceil() as usize + 4;
        let reflections = (longest_tap_ms() * MAX_SIZE * 0.001 * sr).ceil() as usize;
        // Read before the write by a cubic interpolator: two samples are
        // the shortest delay (0 ms is 42 µs at 48 kHz)
        let predelay_heads = Reader::new(sr, 2.0, predelay as f64 - 4.0);
        let line = || DelayLine::new(predelay + reflections + 8);
        let switch = |ms: f64| Fade::new((ms * 0.001 * sr) as usize, false);
        let low_pass = SvfCoeffs::lowpass(sr, 10_000.0);
        let mut p = Self {
            ix,
            sample_rate: sr,
            tank: Tank::new(sr, TANKS, MAX_SIZE),
            predelay: [line(), line()],
            predelay_heads,
            taps: taps(1, sr),
            late: 0.0,
            level: 1.0,
            size: 1.0,
            size_ease: 1.0 - (-1.0 / (SIZE_EASE_MS * 0.001 * sr)).exp() as f32,
            space: 1,
            wanted: 1,
            space_gain: 1.0,
            space_step: 1.0 / (SPACE_FADE_MS * 0.001 * sr) as f32,
            low_cut: [Svf::new(low_pass); 2],
            high_cut: [Svf::new(low_pass); 2],
            smoothers,
            low_cut_on: switch(SWITCH_MS),
            high_cut_on: switch(SWITCH_MS),
            freeze: switch(FREEZE_MS),
            control: 0,
            quiet: u64::MAX,
            fresh: true,
        };
        p.reset();
        p
    }

    fn reset(&mut self) {
        self.set_space(self.wanted);
        for l in self.predelay.iter_mut() {
            l.reset();
        }
        for f in self.low_cut.iter_mut().chain(self.high_cut.iter_mut()) {
            f.reset();
        }
        self.space_gain = 1.0;
        self.control = 0;
        self.quiet = u64::MAX;
        self.fresh = true;
    }

    fn is_ringing(&self) -> bool {
        let reflections = self.predelay[0].max_delay() as f64 - self.predelay_heads.longest();
        (self.quiet as f64) < self.predelay_heads.longest() + reflections + self.tank.reach() as f64 + 8.0
    }

    fn process(&mut self, ctx: &mut Context<'_>) {
        let ix = self.ix;
        let targets = self.targets(ctx);
        let fresh = self.fresh;
        for (s, t) in self.smoothers.iter_mut().zip(targets) {
            if fresh {
                s.reset(t);
            } else {
                s.set_target(t);
            }
        }
        let switches = [
            (&mut self.low_cut_on, ctx.params.get(ix.low_cut) > LOW_CUT_OFF),
            (&mut self.high_cut_on, ctx.params.get(ix.high_cut) < HIGH_CUT_OFF),
            (&mut self.freeze, ctx.params.on(ix.freeze)),
        ];
        for (fade, on) in switches {
            fade.set(on);
            if fresh {
                fade.finish();
            }
        }
        self.wanted = self.wanted(ctx);
        let predelay = 2.0 + f64::from(ctx.params.get(ix.predelay)) * 0.001 * self.sample_rate;
        if fresh {
            if self.wanted != self.space {
                self.set_space(self.wanted);
            }
            self.space_gain = 1.0;
            self.size = self.smoothers[0].current();
            self.predelay_heads.snap(predelay);
            self.control = 0;
            self.fresh = false;
        }

        for i in 0..ctx.frames {
            // A change of space: fade out, empty the tank, fade in
            if self.wanted != self.space {
                self.space_gain -= self.space_step;
                if self.space_gain <= 0.0 {
                    self.space_gain = 0.0;
                    self.set_space(self.wanted);
                }
            } else if self.space_gain < 1.0 {
                self.space_gain = (self.space_gain + self.space_step).min(1.0);
            }

            self.size += (self.smoothers[0].next() - self.size) * self.size_ease;
            let size = self.size;
            if self.control == 0 {
                self.update_controls(f64::from(size));
                self.control = CONTROL_PERIOD;
            }
            self.control -= 1;

            let depth = self.smoothers[1].next();
            let early = self.smoothers[2].next() * EARLY_GAIN;
            let (dry, wet) = mix_gains(self.smoothers[3].next());
            self.predelay_heads.step(predelay, Motion::Jump);
            let low_on = self.low_cut_on.next();
            let high_on = self.high_cut_on.next();
            let hold = self.freeze.next();

            let x = [0, 1].map(|c| ctx.inputs.get(c).and_then(|s| s.get(i)).copied().unwrap_or(0.0));
            let heads = &self.predelay_heads;
            let lines = &self.predelay;
            // The late reverb's input fades with a change of space too, so the
            // emptied lines fill from silence
            let into = [0, 1].map(|c| heads.read(&lines[c], self.late * size) * self.space_gain);
            let mut reflections = [0.0f32; 2];
            if early > 0.0 {
                for (r, side) in reflections.iter_mut().zip(&self.taps) {
                    *r = side.iter().map(|&(at, g, from)| g * heads.read(&lines[from], at * size)).sum::<f32>() * early;
                }
            }
            for (line, x) in self.predelay.iter_mut().zip(x) {
                line.write(x * (1.0 - hold));
            }
            let (late, written) = self.tank.process(into, f64::from(size), depth, hold);

            let loud = written.max(x[0].abs()).max(x[1].abs()) > SILENCE;
            self.quiet = if loud { 0 } else { self.quiet.saturating_add(1) };

            for c in 0..2 {
                let mut v = (reflections[c] + LATE_GAIN * late[c]) * self.space_gain * self.level;
                let lc = self.low_cut[c].process(v);
                v += (lc - v) * low_on;
                let hc = self.high_cut[c].process(v);
                v += (hc - v) * high_on;
                if let Some(o) = ctx.outputs.get_mut(c).and_then(|s| s.get_mut(i)) {
                    *o = dry * x[c] + wet * v;
                }
            }
        }
    }
}
