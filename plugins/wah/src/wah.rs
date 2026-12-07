//! The wah processor.

use crate::info::{Voicing, WAH};
use orx_dsp::filter::swept::{SweptSvf, warp};
use orx_dsp::math::db_to_gain;
use orx_dsp::smooth::Glide;
use orx_dsp::{Smoother, Smoothing};
use orx_plugin::{Config, Context, Plugin, PluginInfo};

/// How a voicing shapes the peak along the travel
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Voice {
    /// Q at the heel over Q at the toe
    pub q_ratio: f32,
    /// Low pass output added under the peak (its DC gain)
    pub bass: f32,
    /// Peak level at the toe over the heel, dB
    pub tilt_db: f32,
    /// Peak level in the middle of the travel at Q 1, dB (the peak grows
    /// as √Q)
    pub level_db: f32,
}

/// The voicings, in choice order. Vintage follows the measurements of
/// the classic inductor wah (J. O. Smith's fit: Q from 8 at the heel to 2
/// at the toe, a pure band pass); Modern keeps the Q nearly even and the
/// bass under the peak.
pub const VOICES: [Voice; 2] = [
    Voice { q_ratio: 4.0, bass: 0.0, tilt_db: -3.0, level_db: 6.5 },
    Voice { q_ratio: 1.5, bass: 0.3, tilt_db: -4.0, level_db: 6.5 },
];

/// Time constant of each of the pedal glide's two lags
pub const PEDAL_GLIDE_MS: f32 = 6.0;
/// Time a change of voicing glides over
const VOICING_MS: f32 = 30.0;
/// Time the heel, toe and resonance glide over (on a log scale)
const RANGE_MS: f32 = 50.0;

/// Port indices
#[derive(Debug, Clone, Copy)]
struct Ix {
    pedal: usize,
    voicing: usize,
    heel: usize,
    toe: usize,
    resonance: usize,
    output: usize,
    sweep: usize,
}

impl Ix {
    fn of(info: &PluginInfo) -> Self {
        let i = |s: &str| info.port_index(s).unwrap_or(usize::MAX);
        Self {
            pedal: i("pedal"),
            voicing: i("voicing"),
            heel: i("heel"),
            toe: i("toe"),
            resonance: i("resonance"),
            output: i("output"),
            sweep: i("sweep"),
        }
    }
}

/// Smoothed values, in the order of [`Wah::targets`]
const LN_HEEL: usize = 0;
const LN_TOE: usize = 1;
const LN_Q: usize = 2;
const LN_RATIO: usize = 3;
const BASS: usize = 4;
const TILT: usize = 5;
const LN_LEVEL: usize = 6;
const OUT: usize = 7;
const SMOOTHED: usize = 8;

/// OR Wah
pub struct Wah {
    ix: Ix,
    sample_rate: f32,
    pedal: Glide,
    smooth: [Smoother; SMOOTHED],
    filter: SweptSvf,
    /// Smoothers snap to the parameters on the next block
    fresh: bool,
}

impl Wah {
    /// Targets of the smoothed values: frequencies, Q and the voicing's
    /// shape on log scales (so a linear ramp is a geometric one)
    fn targets(&self, ctx: &Context<'_>) -> [f32; SMOOTHED] {
        let p = |i: usize| ctx.params.get(i);
        let v = VOICES[Voicing::from_value(ctx.params.int(self.ix.voicing)) as usize];
        let ln = |x: f32| x.max(1e-3).ln();
        [
            ln(p(self.ix.heel)),
            ln(p(self.ix.toe)),
            ln(p(self.ix.resonance)),
            v.q_ratio.ln(),
            v.bass,
            v.tilt_db * core::f32::consts::LN_10 / 20.0,
            v.level_db * core::f32::consts::LN_10 / 20.0,
            db_to_gain(p(self.ix.output)),
        ]
    }
}

impl Plugin for Wah {
    const INFO: &'static PluginInfo = &WAH;

    fn new(config: &Config) -> Self {
        let ix = Ix::of(&WAH);
        let sr = config.sample_rate as f32;
        let ms = [RANGE_MS, RANGE_MS, RANGE_MS, VOICING_MS, VOICING_MS, VOICING_MS, VOICING_MS, 20.0];
        let mut w = Self {
            ix,
            sample_rate: sr,
            pedal: Glide::new(PEDAL_GLIDE_MS, sr, 0.5),
            smooth: ms.map(|ms| Smoother::new(Smoothing::Linear { ms }, sr, 0.0)),
            filter: SweptSvf::default(),
            fresh: true,
        };
        w.reset();
        w
    }

    fn reset(&mut self) {
        self.filter.reset();
        self.fresh = true;
    }

    fn process(&mut self, ctx: &mut Context<'_>) {
        let ix = self.ix;
        let targets = self.targets(ctx);
        let pedal = ctx.params.get(ix.pedal) * 0.01;
        if self.fresh {
            self.pedal.reset(pedal);
            for (s, t) in self.smooth.iter_mut().zip(targets) {
                s.reset(t);
            }
            self.fresh = false;
        } else {
            for (s, t) in self.smooth.iter_mut().zip(targets) {
                s.set_target(t);
            }
        }

        let inv_sr = 1.0 / self.sample_rate;
        for i in 0..ctx.frames {
            let p = self.pedal.next(pedal);
            let s = self.smooth.each_mut().map(|s| s.next());
            // Centre in equal octaves from heel to toe; Q from the
            // voicing's ratio around the middle; peak level as √Q, tilted
            let freq = (s[LN_HEEL] + p * (s[LN_TOE] - s[LN_HEEL])).exp();
            let ln_q = s[LN_Q] + (0.5 - p) * s[LN_RATIO];
            let k = (-ln_q).exp();
            let peak_k = (s[LN_LEVEL] - 0.5 * ln_q + s[TILT] * (p - 0.5)).exp();
            let x = ctx.inputs.first().map_or(0.0, |c| c[i]);
            let b = self.filter.process(x, warp(freq * inv_sr), k);
            if let Some(o) = ctx.outputs.first_mut() {
                o[i] = (peak_k * b.band + s[BASS] * b.low) * s[OUT];
            }
        }
        ctx.meters.set(ix.sweep, self.pedal.value());
    }
}
