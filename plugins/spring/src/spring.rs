//! The plugin around the springs: the driver (dwell), the tank of one to
//! three springs spread to stereo, the filters on the reverb and the mix.

use crate::info::{HIGH_CUT_OFF, LOW_CUT_OFF, SPRING};
use crate::tank::{SPRINGS as COUNT, Setting, Tank};
use orx_dsp::Smoother;
use orx_dsp::Smoothing;
use orx_dsp::adaa::{Adaa1, Tanh};
use orx_dsp::filter::Shape;
use orx_dsp::filter::onepole::OnePole;
use orx_dsp::filter::svf::{Svf, SvfCoeffs};
use orx_dsp::reverb::{SILENCE, mix_gains};
use orx_dsp::xfade::Fade;
use orx_plugin::{Config, Context, Param, Plugin, PluginInfo, PortKind};

/// Coefficients follow their controls on this grid of samples (counted by
/// the plugin, so the output does not depend on the block size)
const CONTROL_PERIOD: u32 = 16;
/// Filter on/off changes crossfade over this time
const SWITCH_MS: f64 = 20.0;
/// Travel time of the springs at no tension and at full tension, s
const LOOSE_S: f64 = 0.058;
const TIGHT_S: f64 = 0.030;
/// Dispersion (stretched all-pass coefficient) at no and full tension
const LOOSE_COEFF: f32 = 0.72;
const TIGHT_COEFF: f32 = 0.55;
/// The springs differ a little, like the springs of a real tank: travel
/// time, dispersion and the seed of their wander
const SPRINGS: [(f64, f32, u32); 3] = [(1.0, 0.0, 11), (0.89, 0.012, 23), (1.13, -0.012, 37)];
/// Gains of each spring to the left and right outputs for one, two and
/// three springs: one is centred, two spread wide, the third sits in the
/// middle; each set keeps the reverb's power
const SPREAD: [[[f32; 2]; 3]; 3] = [
    [[1.0, 1.0], [0.0, 0.0], [0.0, 0.0]],
    [[0.958, 0.287], [0.287, 0.958], [0.0, 0.0]],
    [[0.796, 0.239], [0.239, 0.796], [0.557, 0.557]],
];
/// The driver: gain into the springs at dwell 0 and per step of dwell, dB
const DWELL_MIN_DB: f32 = -12.0;
const DWELL_STEP_DB: f32 = 3.0;
/// High pass of the driver: the springs carry little below it, Hz
const DRIVER_HZ: f64 = 120.0;
/// Level of the high loop (drip) at 100 %
const DRIP_LEVEL: f32 = 1.0;
/// Output level of the tank, so the default sits with the other reverbs
const OUTPUT_GAIN: f32 = 1.1;

#[derive(Debug, Clone, Copy)]
struct Ix {
    dwell: usize,
    decay: usize,
    tension: usize,
    drip: usize,
    springs: usize,
    low_cut: usize,
    high_cut: usize,
    mix: usize,
}

impl Ix {
    fn of(info: &PluginInfo) -> Self {
        let i = |s: &str| info.port_index(s).unwrap_or(usize::MAX);
        Self {
            dwell: i("dwell"),
            decay: i("decay"),
            tension: i("tension"),
            drip: i("drip"),
            springs: i("springs"),
            low_cut: i("low_cut"),
            high_cut: i("high_cut"),
            mix: i("mix"),
        }
    }
}

fn param(info: &PluginInfo, index: usize) -> Param {
    match info.ports.get(index).map(|p| p.kind) {
        Some(PortKind::Param(p)) => p,
        _ => Param::float(0.0, 0.0, 1.0),
    }
}

/// Smoothed controls read from the ports, in this order
const SMOOTHED: usize = 7;
/// The first control-rate one among them
const CONTROL_RATE: usize = 3;
/// Spread smoothing, ms
const SPREAD_MS: f32 = 30.0;

/// OR Spring
pub struct Spring {
    ix: Ix,
    sample_rate: f64,
    tank: Tank,
    /// The spring was cleared after it fell silent and out of the mix
    cleared: [bool; 3],
    driver_high_pass: OnePole,
    driver: Adaa1,
    low_cut: [Svf; 2],
    high_cut: [Svf; 2],
    /// dwell, drip, mix, then the control-rate ones: decay, tension, low
    /// and high cut
    smoothers: [Smoother; SMOOTHED],
    /// Gains of each spring to each output
    spread: [[Smoother; 2]; 3],
    low_cut_on: Fade,
    high_cut_on: Fade,
    /// Samples to the next coefficient update
    control: u32,
    /// Samples since anything above silence went into or through the tank
    quiet: u64,
    /// Smoothers snap to the parameters on the next block
    fresh: bool,
}

impl Spring {
    fn ports(ix: Ix) -> [usize; SMOOTHED] {
        [ix.dwell, ix.drip, ix.mix, ix.decay, ix.tension, ix.low_cut, ix.high_cut]
    }

    /// Advance the control-rate smoothers by a period and set the
    /// coefficients
    fn update_controls(&mut self) {
        let sr = self.sample_rate;
        let [decay, tension, low_cut, high_cut] =
            core::array::from_fn(|k| f64::from(self.smoothers[CONTROL_RATE + k].skip(CONTROL_PERIOD as usize)));
        let t = (tension * 0.01).clamp(0.0, 1.0);
        let delay = (LOOSE_S + (TIGHT_S - LOOSE_S) * t) * sr;
        let coeff = LOOSE_COEFF + (TIGHT_COEFF - LOOSE_COEFF) * t as f32;
        self.tank.set_decay(decay);
        for (k, (ratio, offset, _)) in SPRINGS.into_iter().enumerate() {
            self.tank.set(k, Setting { delay: delay * ratio, coeff: coeff + offset });
        }
        let q = core::f64::consts::FRAC_1_SQRT_2;
        let lc = SvfCoeffs::new(Shape::Highpass, sr, low_cut, q, 0.0);
        let hc = SvfCoeffs::lowpass(sr, high_cut);
        for (l, h) in self.low_cut.iter_mut().zip(self.high_cut.iter_mut()) {
            l.set(lc);
            h.set(hc);
        }
    }
}

impl Plugin for Spring {
    const INFO: &'static PluginInfo = &SPRING;
    const TRAILS: bool = true;

    fn new(config: &Config) -> Self {
        let info = Self::INFO;
        let ix = Ix::of(info);
        let sr = config.sample_rate;
        let smoothers = Self::ports(ix).map(|i| {
            let p = param(info, i);
            Smoother::new(p.smoothing, sr as f32, p.default)
        });
        let longest = LOOSE_S * sr * SPRINGS.iter().map(|s| s.0).fold(1.0, f64::max);
        let switch = |ms: f64| Fade::new((ms * 0.001 * sr) as usize, false);
        let low_pass = SvfCoeffs::lowpass(sr, 10_000.0);
        let mut p = Self {
            ix,
            sample_rate: sr,
            tank: Tank::new(sr, longest, SPRINGS.map(|s| s.2)),
            cleared: [false; 3],
            driver_high_pass: OnePole::new(sr, DRIVER_HZ),
            driver: Adaa1::default(),
            low_cut: [Svf::new(low_pass); 2],
            high_cut: [Svf::new(low_pass); 2],
            smoothers,
            spread: core::array::from_fn(|_| {
                [0, 1].map(|_| Smoother::new(Smoothing::Linear { ms: SPREAD_MS }, sr as f32, 0.0))
            }),
            low_cut_on: switch(SWITCH_MS),
            high_cut_on: switch(SWITCH_MS),
            control: 0,
            quiet: u64::MAX,
            fresh: true,
        };
        p.reset();
        p
    }

    fn reset(&mut self) {
        self.tank.reset();
        self.cleared = [true; 3];
        self.driver_high_pass.reset();
        self.driver.reset();
        for f in self.low_cut.iter_mut().chain(self.high_cut.iter_mut()) {
            f.reset();
        }
        self.control = 0;
        self.quiet = u64::MAX;
        self.fresh = true;
    }

    fn is_ringing(&self) -> bool {
        (self.quiet as f64) < self.tank.reach() as f64 + 8.0
    }

    fn process(&mut self, ctx: &mut Context<'_>) {
        let ix = self.ix;
        let fresh = self.fresh;
        let mut targets = Self::ports(ix).map(|i| ctx.params.get(i));
        targets[1] *= 0.01 * DRIP_LEVEL;
        targets[2] *= 0.01;
        for (s, t) in self.smoothers.iter_mut().zip(targets) {
            if fresh {
                s.reset(t);
            } else {
                s.set_target(t);
            }
        }
        let count = (ctx.params.get(ix.springs).round() as usize).clamp(1, 3);
        let spread = SPREAD.get(count - 1).copied().unwrap_or(SPREAD[0]);
        for (gains, targets) in self.spread.iter_mut().zip(spread) {
            for (g, t) in gains.iter_mut().zip(targets) {
                if fresh {
                    g.reset(t);
                } else {
                    g.set_target(t);
                }
            }
        }
        let switches = [
            (&mut self.low_cut_on, ctx.params.get(ix.low_cut) > LOW_CUT_OFF),
            (&mut self.high_cut_on, ctx.params.get(ix.high_cut) < HIGH_CUT_OFF),
        ];
        for (fade, on) in switches {
            fade.set(on);
            if fresh {
                fade.finish();
            }
        }
        if fresh {
            self.control = 0;
            self.fresh = false;
        }
        let ln10_20 = core::f32::consts::LN_10 / 20.0;
        for i in 0..ctx.frames {
            if self.control == 0 {
                self.update_controls();
                self.control = CONTROL_PERIOD;
            }
            self.control -= 1;

            let dwell = self.smoothers[0].next();
            let drip = self.smoothers[1].next();
            let (dry, wet) = mix_gains(self.smoothers[2].next());
            let low_on = self.low_cut_on.next();
            let high_on = self.high_cut_on.next();

            let x = [0, 1].map(|c| ctx.inputs.get(c).and_then(|s| s.get(i)).copied().unwrap_or(0.0));
            // The driver: a transistor stage pushing the transducer, its
            // level rising with the dwell but only half as fast as its gain
            let drive = ((DWELL_MIN_DB + DWELL_STEP_DB * dwell) * ln10_20).exp();
            let mono = self.driver_high_pass.highpass(0.5 * (x[0] + x[1]));
            let driven = self.driver.process(&Tanh, drive * mono) / drive.sqrt();

            // A spring out of the mix is not played, and cleared once so it
            // comes back empty
            let mut on = [false; COUNT];
            let mut gains = [[0.0f32; 2]; COUNT];
            for (k, spread) in self.spread.iter_mut().enumerate() {
                let g = spread.each_mut().map(|g| (g.next(), g.target()));
                if g.iter().all(|&(g, t)| g == 0.0 && t == 0.0) {
                    if !self.cleared[k] {
                        self.tank.reset_spring(k);
                        self.cleared[k] = true;
                    }
                    continue;
                }
                self.cleared[k] = false;
                on[k] = true;
                gains[k] = g.map(|(g, _)| g);
            }
            let (low, high, peak) = self.tank.process(driven, on);
            let stored = peak.max(driven.abs());
            let mut out = [0.0f32; 2];
            for k in 0..COUNT {
                let v = (low[k] + drip * high[k]) * OUTPUT_GAIN;
                out[0] += gains[k][0] * v;
                out[1] += gains[k][1] * v;
            }
            let loud = stored.max(x[0].abs()).max(x[1].abs()) > SILENCE;
            self.quiet = if loud { 0 } else { self.quiet.saturating_add(1) };

            for c in 0..2 {
                let mut v = out[c];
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
