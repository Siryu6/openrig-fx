//! The two plugins around the engine.

use crate::engine::Engine;
use crate::info::{SHIMMER, SWELL, Target};
use crate::swell::Swell as Envelope;
use orx_dsp::Smoother;
use orx_dsp::xfade::Fade;
use orx_plugin::{Config, Context, Plugin, PluginInfo, PortKind};

/// The swell target fades between the reverb only and everything over
/// this time
const TARGET_MS: f64 = 20.0;

/// Input sample `i` of channel `c` (0 when the host gave fewer)
#[inline]
fn input(ctx: &Context<'_>, c: usize, i: usize) -> f32 {
    ctx.inputs.get(c).and_then(|s| s.get(i)).copied().unwrap_or(0.0)
}

#[inline]
fn output(ctx: &mut Context<'_>, i: usize, y: [f32; 2]) {
    for (c, v) in y.into_iter().enumerate() {
        if let Some(o) = ctx.outputs.get_mut(c).and_then(|s| s.get_mut(i)) {
            *o = v;
        }
    }
}

/// OR Shimmer
pub struct Shimmer {
    engine: Engine,
    fresh: bool,
}

impl Plugin for Shimmer {
    const INFO: &'static PluginInfo = &SHIMMER;
    const TRAILS: bool = true;

    fn new(config: &Config) -> Self {
        Self { engine: Engine::new(&SHIMMER, config.sample_rate), fresh: true }
    }

    fn reset(&mut self) {
        self.engine.reset();
        self.fresh = true;
    }

    fn is_ringing(&self) -> bool {
        self.engine.is_ringing()
    }

    fn process(&mut self, ctx: &mut Context<'_>) {
        self.engine.begin(ctx, self.fresh);
        self.fresh = false;
        for i in 0..ctx.frames {
            let x = [input(ctx, 0, i), input(ctx, 1, i)];
            let y = self.engine.frame(x, 1.0, 1.0);
            output(ctx, i, y);
        }
    }
}

/// OR Swell
pub struct Swell {
    engine: Engine,
    envelope: Envelope,
    /// Rise time, samples
    rise: Smoother,
    /// Rise, sensitivity, target, the level meter
    ix: [usize; 4],
    /// The dry signal swells too (All)
    all: Fade,
    sample_rate: f64,
    fresh: bool,
}

/// Threshold of a sensitivity (0 to 100 %), linear: −20 dBFS at 0 %,
/// −70 dBFS at 100 %
pub fn threshold(sensitivity: f32) -> f32 {
    orx_dsp::math::db_to_gain(-20.0 - 0.5 * sensitivity.clamp(0.0, 100.0))
}

impl Plugin for Swell {
    const INFO: &'static PluginInfo = &SWELL;
    const TRAILS: bool = true;

    fn new(config: &Config) -> Self {
        let sr = config.sample_rate;
        let i = |s: &str| SWELL.port_index(s).unwrap_or(usize::MAX);
        let rise = match SWELL.ports.get(i("rise")).map(|p| p.kind) {
            Some(PortKind::Param(p)) => Smoother::new(p.smoothing, sr as f32, p.default * 0.001 * sr as f32),
            _ => Smoother::new(orx_dsp::Smoothing::Linear { ms: 50.0 }, sr as f32, 0.5 * sr as f32),
        };
        Self {
            engine: Engine::new(&SWELL, sr),
            envelope: Envelope::new(sr as f32),
            rise,
            ix: [i("rise"), i("sensitivity"), i("swell"), i("swell_gain")],
            all: Fade::new((TARGET_MS * 0.001 * sr) as usize, false),
            sample_rate: sr,
            fresh: true,
        }
    }

    fn reset(&mut self) {
        self.engine.reset();
        self.envelope.reset();
        self.fresh = true;
    }

    fn is_ringing(&self) -> bool {
        self.engine.is_ringing()
    }

    fn process(&mut self, ctx: &mut Context<'_>) {
        let [rise, sensitivity, target, meter] = self.ix;
        self.engine.begin(ctx, self.fresh);
        let rise = ctx.params.get(rise) * 0.001 * self.sample_rate as f32;
        let threshold = threshold(ctx.params.get(sensitivity));
        self.all.set(Target::from_value(ctx.params.int(target)) == Target::All);
        if self.fresh {
            self.rise.reset(rise);
            self.all.finish();
            self.fresh = false;
        } else {
            self.rise.set_target(rise);
        }
        for i in 0..ctx.frames {
            let x = [input(ctx, 0, i), input(ctx, 1, i)];
            let g = self.envelope.next(x[0].abs().max(x[1].abs()), threshold, self.rise.next());
            let all = self.all.next();
            let y = self.engine.frame(x, g, 1.0 + (g - 1.0) * all);
            output(ctx, i, y);
        }
        ctx.meters.set(meter, self.envelope.gain());
    }
}
