//! The plugin: one pitch analysis, the analog dividers and the poly
//! voices on it, the levels and the tone.

use crate::analog::{Divider, Octaves};
use crate::info::{Mode, OCTAVER};
use orx_dsp::Smoother;
use orx_dsp::filter::swept::{SweptSvf, warp};
use orx_dsp::pitch::{self, Analysis, Voice};
use orx_dsp::xfade::Fade;
use orx_plugin::{Config, Context, Param, Plugin, PluginInfo, PortKind};

/// Mode of the poly voices: the low latency one
pub const POLY_MODE: pitch::Mode = pitch::TIGHT;
/// Pitch ratios of the poly voices: an octave down, two down, one up
pub const RATIOS: [f64; 3] = [0.5, 0.25, 2.0];
/// Time a change of mode crossfades over, ms
pub const MODE_FADE_MS: f64 = 20.0;
/// Damping of the tone low pass (Butterworth)
const TONE_K: f32 = core::f32::consts::SQRT_2;

/// Port indices
#[derive(Debug, Clone, Copy)]
struct Ix {
    mode: usize,
    levels: [usize; 4],
    tone: usize,
    note: usize,
    tracking: usize,
}

fn param(info: &PluginInfo, i: usize) -> Param {
    match info.ports.get(i).map(|p| p.kind) {
        Some(PortKind::Param(p)) => p,
        _ => Param::float(0.0, 0.0, 1.0),
    }
}

/// OR Octaver
pub struct Octaver {
    ix: Ix,
    rate: f64,
    analysis: Analysis,
    divider: Divider,
    voices: [Voice; 3],
    /// Direct, oct −1, oct −2, oct +1, 0 to 1
    levels: [Smoother; 4],
    tone: Smoother,
    tone_filter: SweptSvf,
    mode: Mode,
    /// 0 analog, 1 poly
    fade: Fade,
    fresh: bool,
}

impl Octaver {
    fn levels(&self, ctx: &Context<'_>) -> [f32; 4] {
        self.ix.levels.map(|i| 0.01 * ctx.params.get(i))
    }

    fn set_mode(&mut self, mode: Mode, now: bool) {
        self.mode = mode;
        self.fade.set(mode == Mode::Poly);
        if now {
            self.fade.finish();
        }
    }
}

impl Plugin for Octaver {
    const INFO: &'static PluginInfo = &OCTAVER;

    fn new(config: &Config) -> Self {
        let i = |s: &str| OCTAVER.port_index(s).unwrap_or(usize::MAX);
        let ix = Ix {
            mode: i("mode"),
            levels: [i("direct"), i("sub1"), i("sub2"), i("up")],
            tone: i("tone"),
            note: i("note"),
            tracking: i("tracking"),
        };
        let rate = config.sample_rate;
        let sr = rate as f32;
        let levels = ix.levels.map(|i| {
            let p = param(&OCTAVER, i);
            Smoother::new(p.smoothing, sr, 0.01 * p.default)
        });
        let tone = param(&OCTAVER, ix.tone);
        Self {
            ix,
            rate,
            analysis: Analysis::new(rate),
            divider: Divider::new(rate),
            voices: core::array::from_fn(|_| Voice::new(rate, POLY_MODE)),
            levels,
            tone: Smoother::new(tone.smoothing, sr, tone.default),
            tone_filter: SweptSvf::default(),
            mode: Mode::Analog,
            fade: Fade::new((MODE_FADE_MS * 0.001 * rate).round() as usize, false),
            fresh: true,
        }
    }

    fn reset(&mut self) {
        self.analysis.reset();
        self.divider.reset();
        for v in self.voices.iter_mut() {
            v.reset();
        }
        self.tone_filter.reset();
        self.fresh = true;
    }

    fn latency(&self) -> u32 {
        match self.mode {
            Mode::Analog => 0,
            Mode::Poly => POLY_MODE.latency(self.rate) as u32,
        }
    }

    fn max_latency(config: &Config) -> u32 {
        POLY_MODE.latency(config.sample_rate) as u32
    }

    fn process(&mut self, ctx: &mut Context<'_>) {
        let ix = self.ix;
        let levels = self.levels(ctx);
        let tone = ctx.params.get(ix.tone);
        let mode = Mode::from_value(ctx.params.int(ix.mode));
        if self.fresh {
            self.fresh = false;
            for (s, l) in self.levels.iter_mut().zip(levels) {
                s.reset(l);
            }
            self.tone.reset(tone);
            self.set_mode(mode, true);
        } else {
            for (s, l) in self.levels.iter_mut().zip(levels) {
                s.set_target(l);
            }
            self.tone.set_target(tone);
            if mode != self.mode {
                self.set_mode(mode, false);
            }
        }

        let inv_rate = (1.0 / self.rate) as f32;
        let (Some(input), Some(output)) = (ctx.inputs.first(), ctx.outputs.first_mut()) else {
            return;
        };
        for (x, y) in input.iter().zip(output.iter_mut()).take(ctx.frames) {
            let x = if x.is_finite() { *x } else { 0.0 };
            self.analysis.push(x);
            // The divider follows the newest analysis (it changes every
            // 256 samples, so this is a comparison most of the time)
            self.divider.track(&self.analysis);
            let poly = self.fade.next();
            let [direct, sub1, sub2, up] = self.levels.each_mut().map(|s| s.next());
            let (mut dry, mut octaves) = (0.0f32, 0.0f32);
            if poly < 1.0 {
                let Octaves { sub1: a, sub2: b, up: c } = self.divider.process(x);
                let analog = 1.0 - poly;
                dry += analog * x;
                octaves += analog * (sub1 * a + sub2 * b + up * c);
            }
            if poly > 0.0 {
                // Three heads on one analysis; their dry outputs are the
                // same input delayed by the same latency
                let [v1, v2, v3] = &mut self.voices;
                let analysis = &self.analysis;
                let (a, d) = v1.process(analysis, RATIOS[0]);
                let b = v2.process(analysis, RATIOS[1]).0;
                let c = v3.process(analysis, RATIOS[2]).0;
                dry += poly * d;
                octaves += poly * (sub1 * a + sub2 * b + up * c);
            }
            let g = warp(self.tone.next() * inv_rate);
            let toned = self.tone_filter.process(octaves, g, TONE_K).low;
            *y = direct * dry + toned;
        }
        // Voices left behind start again at their centre
        if self.fade.is_settled() {
            match self.mode {
                Mode::Analog => {
                    for v in self.voices.iter_mut() {
                        v.reset();
                    }
                }
                Mode::Poly => self.divider.reset(),
            }
        }

        let note = self.analysis.note().map_or(0.0, |n| n.round().clamp(0.0, 127.0) as f32);
        ctx.meters.set(ix.note, note);
        ctx.meters.set(ix.tracking, self.analysis.confidence());
    }
}
