//! The plugin: the pedal's bend, one shifter (two in series past an
//! octave up), the mix.

use crate::info::{Mode, WHAMMY};
use orx_dsp::Smoother;
use orx_dsp::pitch::{self, Analysis, Voice};
use orx_plugin::{Config, Context, Param, Plugin, PluginInfo, PortKind};

/// Widest interval one shifter covers upward, semitones (its ratio of 2)
pub const ONE_STAGE: f32 = 12.0;
/// Time the output fades out, and back in, around a change of mode or of
/// the number of shifters, ms
pub const REBUILD_FADE_MS: f64 = 10.0;

/// Port indices
#[derive(Debug, Clone, Copy)]
struct Ix {
    pedal: usize,
    toe: usize,
    heel: usize,
    detune: usize,
    glide: usize,
    mix: usize,
    mode: usize,
    bend: usize,
    note: usize,
    tracking: usize,
}

fn param(info: &PluginInfo, i: usize) -> Param {
    match info.ports.get(i).map(|p| p.kind) {
        Some(PortKind::Param(p)) => p,
        _ => Param::float(0.0, 0.0, 1.0),
    }
}

fn shifter_mode(mode: Mode) -> pitch::Mode {
    match mode {
        Mode::Tight => pitch::TIGHT,
        Mode::Quality => pitch::QUALITY,
    }
}

/// How the shift is made: the latency mode and one or two shifters
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Layout {
    mode: Mode,
    stages: usize,
}

impl Layout {
    fn latency(&self, rate: f64) -> usize {
        self.stages * shifter_mode(self.mode).latency(rate)
    }
}

/// The bend in semitones: two one-pole lags in series, so that a step of
/// the pedal becomes an S-curve
#[derive(Debug, Clone, Copy, Default)]
struct Bend {
    first: f64,
    value: f64,
    k: f64,
}

impl Bend {
    fn set_time(&mut self, ms: f64, rate: f64) {
        self.k = 1.0 - (-1000.0 / (ms * rate)).exp();
    }

    fn reset(&mut self, value: f64) {
        self.first = value;
        self.value = value;
    }

    #[inline]
    fn next(&mut self, target: f64) -> f64 {
        self.first += self.k * (target - self.first);
        self.value += self.k * (self.first - self.value);
        self.value
    }
}

/// OR Whammy
pub struct Whammy {
    ix: Ix,
    rate: f64,
    /// The guitar's analysis, and the first shifter's output analysed
    /// again for the second
    analysis: Analysis,
    second: Analysis,
    voices: [Voice; 2],
    bend: Bend,
    detune: Smoother,
    mix: Smoother,
    /// Layout playing now, and the one asked for
    layout: Layout,
    /// Output level of the rebuild fade, and its step per sample
    level: f32,
    step: f32,
    /// Samples the output stays silent after a rebuild, while the second
    /// shifter's input fills
    hold: usize,
    fresh: bool,
}

impl Whammy {
    fn apply(&mut self, layout: Layout) {
        self.layout = layout;
        let mode = shifter_mode(layout.mode);
        for v in self.voices.iter_mut() {
            v.set_mode_now(mode);
        }
        self.second.reset();
        self.hold = (layout.stages - 1) * mode.latency(self.rate);
    }

    /// Bend at the toe, semitones
    fn toe(&self, ctx: &Context<'_>, detune: f32) -> f32 {
        ctx.params.get(self.ix.toe) + 0.01 * detune
    }

    /// The layout the settings ask for
    fn wanted(&self, ctx: &Context<'_>) -> Layout {
        let highest = ctx.params.get(self.ix.heel).max(self.toe(ctx, ctx.params.get(self.ix.detune)));
        Layout { mode: Mode::from_value(ctx.params.int(self.ix.mode)), stages: if highest > ONE_STAGE { 2 } else { 1 } }
    }
}

impl Plugin for Whammy {
    const INFO: &'static PluginInfo = &WHAMMY;

    fn new(config: &Config) -> Self {
        let i = |s: &str| WHAMMY.port_index(s).unwrap_or(usize::MAX);
        let ix = Ix {
            pedal: i("pedal"),
            toe: i("toe"),
            heel: i("heel"),
            detune: i("detune"),
            glide: i("glide"),
            mix: i("mix"),
            mode: i("mode"),
            bend: i("bend"),
            note: i("note"),
            tracking: i("tracking"),
        };
        let rate = config.sample_rate;
        let sr = rate as f32;
        let smoother = |i: usize, scale: f32| {
            let p = param(&WHAMMY, i);
            Smoother::new(p.smoothing, sr, scale * p.default)
        };
        let layout = Layout { mode: Mode::Tight, stages: 1 };
        Self {
            ix,
            rate,
            analysis: Analysis::new(rate),
            second: Analysis::new(rate),
            voices: core::array::from_fn(|_| Voice::new(rate, pitch::TIGHT)),
            bend: Bend::default(),
            detune: smoother(ix.detune, 1.0),
            mix: smoother(ix.mix, 0.01),
            layout,
            level: 1.0,
            step: (1000.0 / (REBUILD_FADE_MS * rate)) as f32,
            hold: 0,
            fresh: true,
        }
    }

    fn reset(&mut self) {
        self.analysis.reset();
        self.second.reset();
        for v in self.voices.iter_mut() {
            v.reset();
        }
        self.level = 1.0;
        self.hold = 0;
        self.fresh = true;
    }

    fn latency(&self) -> u32 {
        self.layout.latency(self.rate) as u32
    }

    fn max_latency(config: &Config) -> u32 {
        (2 * pitch::QUALITY.latency(config.sample_rate)) as u32
    }

    fn process(&mut self, ctx: &mut Context<'_>) {
        let ix = self.ix;
        let pedal = f64::from(0.01 * ctx.params.get(ix.pedal).clamp(0.0, 100.0));
        let heel = f64::from(ctx.params.get(ix.heel));
        let detune = ctx.params.get(ix.detune);
        let mix = 0.01 * ctx.params.get(ix.mix);
        let wanted = self.wanted(ctx);
        self.bend.set_time(f64::from(ctx.params.get(ix.glide).max(1.0)), self.rate);
        if self.fresh {
            self.fresh = false;
            self.detune.reset(detune);
            self.mix.reset(mix);
            self.apply(wanted);
            self.hold = 0;
            let toe = f64::from(self.toe(ctx, detune));
            self.bend.reset(heel + pedal * (toe - heel));
        } else {
            self.detune.set_target(detune);
            self.mix.set_target(mix);
        }
        let toe = f64::from(ctx.params.get(ix.toe));

        let (Some(input), Some(output)) = (ctx.inputs.first(), ctx.outputs.first_mut()) else {
            return;
        };
        for (x, y) in input.iter().zip(output.iter_mut()).take(ctx.frames) {
            // A change of layout: fade out, rebuild, wait for a second
            // shifter's input to fill, fade back in
            if wanted != self.layout {
                self.level = (self.level - self.step).max(0.0);
                if self.level == 0.0 {
                    self.apply(wanted);
                }
            } else if self.hold > 0 {
                self.hold -= 1;
            } else if self.level < 1.0 {
                self.level = (self.level + self.step).min(1.0);
            }
            let x = if x.is_finite() { *x } else { 0.0 };
            self.analysis.push(x);
            let top = toe + 0.01 * f64::from(self.detune.next());
            let semitones = self.bend.next(heel + pedal * (top - heel));
            let m = self.mix.next();
            let (wet, dry) = if self.layout.stages == 1 {
                self.voices[0].process(&self.analysis, (semitones / 12.0).exp2())
            } else {
                // Half the interval in each shifter
                let r = (semitones / 24.0).exp2();
                let [first, second] = &mut self.voices;
                let w = first.process(&self.analysis, r).0;
                self.second.push(w);
                let wet = second.process(&self.second, r).0;
                (wet, self.analysis.delayed(first.latency() + second.latency()))
            };
            *y = self.level * (wet * m + dry * (1.0 - m));
        }

        ctx.meters.set(ix.bend, self.bend.value as f32);
        let note = self.analysis.note().map_or(0.0, |n| n.round().clamp(0.0, 127.0) as f32);
        ctx.meters.set(ix.note, note);
        ctx.meters.set(ix.tracking, self.analysis.confidence());
    }
}
