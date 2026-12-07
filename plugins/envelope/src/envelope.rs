//! The envelope filter processor.

use crate::info::ENVELOPE_FILTER;
use orx_dsp::env::EnvelopeFollower;
use orx_dsp::filter::swept::{SweptSvf, warp};
use orx_dsp::math::db_to_gain;
use orx_dsp::modulation::Lag;
use orx_dsp::{Smoother, Smoothing};
use orx_plugin::{Config, Context, Plugin, PluginInfo};

/// Time constant of the fixed lag after the follower, which smooths the
/// ripple of the rectified signal before it moves the filter
pub const RIPPLE_MS: f32 = 3.0;
/// Level of the low pass output, times `Q^LP_Q_POWER`: its peak grows as
/// `Q^¾` (close to the band pass's `2·√Q`) while its passband drops a
/// little as the resonance rises, so turning it up does not jump in level
pub const LP_LEVEL: f32 = 1.4;
pub const LP_Q_POWER: f32 = -0.25;
/// Level of the band pass at its centre at Q 1; the peak grows as `√Q`
/// as in the wah, the band narrowing as it rises
pub const BP_LEVEL: f32 = 2.0;
/// Time the direction and the type crossfade over
const SWITCH_MS: f32 = 20.0;
/// Time the frequencies and the resonance glide over (on a log scale)
const RANGE_MS: f32 = 50.0;

/// Sweep position for an envelope `e` (the follower's output after the
/// sensitivity): `1 − e^(−e)`, linear for soft playing and settling at the
/// top of the range for loud playing instead of stopping at it
#[inline]
pub fn position(e: f32) -> f32 {
    1.0 - (-e.max(0.0)).exp()
}

/// Port indices
#[derive(Debug, Clone, Copy)]
struct Ix {
    sensitivity: usize,
    resonance: usize,
    low: usize,
    high: usize,
    direction: usize,
    kind: usize,
    attack: usize,
    release: usize,
    mix: usize,
    output: usize,
    sweep: usize,
}

impl Ix {
    fn of(info: &PluginInfo) -> Self {
        let i = |s: &str| info.port_index(s).unwrap_or(usize::MAX);
        Self {
            sensitivity: i("sensitivity"),
            resonance: i("resonance"),
            low: i("low"),
            high: i("high"),
            direction: i("direction"),
            kind: i("type"),
            attack: i("attack"),
            release: i("release"),
            mix: i("mix"),
            output: i("output"),
            sweep: i("sweep"),
        }
    }
}

/// Smoothed values, in the order of [`EnvelopeFilter::targets`]
const LN_LOW: usize = 0;
const LN_HIGH: usize = 1;
const LN_Q: usize = 2;
const SENS: usize = 3;
const DOWN: usize = 4;
const BAND: usize = 5;
const MIX: usize = 6;
const OUT: usize = 7;
const SMOOTHED: usize = 8;

/// OR Envelope Filter
pub struct EnvelopeFilter {
    ix: Ix,
    sample_rate: f32,
    follower: EnvelopeFollower,
    ripple: Lag,
    smooth: [Smoother; SMOOTHED],
    filter: SweptSvf,
    /// Sweep position of the last sample, for the meter
    position: f32,
    /// Smoothers snap to the parameters on the next block
    fresh: bool,
}

impl EnvelopeFilter {
    fn targets(&self, ctx: &Context<'_>) -> [f32; SMOOTHED] {
        let p = |i: usize| ctx.params.get(i);
        let ln = |x: f32| x.max(1e-3).ln();
        [
            ln(p(self.ix.low)),
            ln(p(self.ix.high)),
            ln(p(self.ix.resonance)),
            db_to_gain(p(self.ix.sensitivity)),
            if ctx.params.int(self.ix.direction) == 1 { 1.0 } else { 0.0 },
            if ctx.params.int(self.ix.kind) == 1 { 1.0 } else { 0.0 },
            p(self.ix.mix) * 0.01,
            db_to_gain(p(self.ix.output)),
        ]
    }
}

impl Plugin for EnvelopeFilter {
    const INFO: &'static PluginInfo = &ENVELOPE_FILTER;

    fn new(config: &Config) -> Self {
        let sr = config.sample_rate as f32;
        let ms = [RANGE_MS, RANGE_MS, RANGE_MS, 20.0, SWITCH_MS, SWITCH_MS, 20.0, 20.0];
        let mut e = Self {
            ix: Ix::of(&ENVELOPE_FILTER),
            sample_rate: sr,
            follower: EnvelopeFollower::new(8.0, 200.0, sr),
            ripple: Lag::new(f64::from(RIPPLE_MS), f64::from(RIPPLE_MS), config.sample_rate, 0.0),
            smooth: ms.map(|ms| Smoother::new(Smoothing::Linear { ms }, sr, 0.0)),
            filter: SweptSvf::default(),
            position: 0.0,
            fresh: true,
        };
        e.reset();
        e
    }

    fn reset(&mut self) {
        self.follower.reset();
        self.ripple.reset(0.0);
        self.filter.reset();
        self.position = 0.0;
        self.fresh = true;
    }

    fn process(&mut self, ctx: &mut Context<'_>) {
        let ix = self.ix;
        let targets = self.targets(ctx);
        if self.fresh {
            for (s, t) in self.smooth.iter_mut().zip(targets) {
                s.reset(t);
            }
            self.fresh = false;
        } else {
            for (s, t) in self.smooth.iter_mut().zip(targets) {
                s.set_target(t);
            }
        }
        self.follower.set_times(ctx.params.get(ix.attack), ctx.params.get(ix.release), self.sample_rate);

        let inv_sr = 1.0 / self.sample_rate;
        for i in 0..ctx.frames {
            let s = self.smooth.each_mut().map(|s| s.next());
            let x = ctx.inputs.first().map_or(0.0, |c| c[i]);
            let e = self.ripple.process(self.follower.process(x * s[SENS]));
            // Up: the envelope opens the filter from Low toward High;
            // Down: it closes it from High toward Low
            let p = position(e);
            let p = p + s[DOWN] * (1.0 - 2.0 * p);
            let freq = (s[LN_LOW] + p * (s[LN_HIGH] - s[LN_LOW])).exp();
            let k = (-s[LN_Q]).exp();
            let b = self.filter.process(x, warp(freq * inv_sr), k);
            let lp = b.low * LP_LEVEL * (LP_Q_POWER * s[LN_Q]).exp();
            let bp = b.band * BP_LEVEL * k.sqrt();
            let wet = lp + s[BAND] * (bp - lp);
            if let Some(o) = ctx.outputs.first_mut() {
                o[i] = (x + s[MIX] * (wet - x)) * s[OUT];
            }
            self.position = p;
        }
        ctx.meters.set(ix.sweep, self.position);
    }
}
