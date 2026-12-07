//! The vibe processor.

use crate::info::{MONO, Mode, STEREO};
use orx_dsp::filter::allpass::{Allpass1, warp};
use orx_dsp::lfo::{Phasor, sine};
use orx_dsp::math::db_to_gain;
use orx_dsp::modulation::Lamp;
use orx_dsp::{Smoother, Smoothing};
use orx_plugin::{Config, Context, Param, Plugin, PluginInfo, PortKind};

/// Capacitors of the four phase stages, farads: the staggering that
/// spreads their corners over the spectrum
pub(crate) const CAPS: [f32; 4] = [15e-9, 220e-9, 470e-12, 4.7e-9];
/// Photocell resistance under full light and in the dark, ohms
pub(crate) const R_BRIGHT: f32 = 4_000.0;
pub(crate) const R_DARK: f32 = 250_000.0;
/// Wet share of each mode, and the time a change of mode glides over
const CHORUS_WET: f32 = 0.5;
const VIBRATO_WET: f32 = 1.0;
const MODE_GLIDE_MS: f32 = 10.0;
/// Fastest oscillator when synced to a fast tempo
const MAX_SYNC_RATE: f64 = 20.0;

/// Port indices, found by symbol (they differ between the variants)
#[derive(Debug, Clone, Copy)]
struct Ix {
    speed: usize,
    sync: usize,
    intensity: usize,
    mode: usize,
    output: usize,
    phase: usize,
}

impl Ix {
    fn of(info: &PluginInfo) -> Self {
        let i = |s: &str| info.port_index(s).unwrap_or(usize::MAX);
        Self {
            speed: i("speed"),
            sync: i("sync"),
            intensity: i("intensity"),
            mode: i("mode"),
            output: i("output"),
            phase: i("lfo_phase"),
        }
    }
}

fn param(info: &PluginInfo, index: usize) -> Param {
    match info.ports.get(index).map(|p| p.kind) {
        Some(PortKind::Param(p)) => p,
        _ => Param::float(0.0, 0.0, 1.0),
    }
}

/// Lamp current at oscillator value `s` in [-1, 1] and intensity `i` in [0, 1]
#[inline]
pub(crate) fn current(s: f32, i: f32) -> f32 {
    0.5 + 0.5 * i * s
}

/// Photocell resistance at conductance `g` in [0, 1]: the lit part in
/// parallel with the dark resistance
#[inline]
pub(crate) fn resistance(g: f32) -> f32 {
    1.0 / (g / R_BRIGHT + 1.0 / R_DARK)
}

/// OR Vibe with `C` channels (1 or 2)
pub struct Vibe<const C: usize> {
    ix: Ix,
    sample_rate: f64,
    lfo: Phasor,
    lamp: Lamp,
    speed: Smoother,
    intensity: Smoother,
    wet: Smoother,
    output: Smoother,
    stages: [[Allpass1; 4]; C],
    /// Smoothers snap to the parameters on the next block
    fresh: bool,
}

impl<const C: usize> Vibe<C> {
    /// Oscillator rate now: the tempo division when synced and the tempo known
    fn target_rate(&self, ctx: &Context<'_>) -> f32 {
        match orx_plugin::tempo::seconds(ctx.params.int(self.ix.sync), ctx.position.bpm) {
            Some(period) => (1.0 / period).clamp(0.01, MAX_SYNC_RATE) as f32,
            None => ctx.params.get(self.ix.speed),
        }
    }
}

impl<const C: usize> Plugin for Vibe<C> {
    const INFO: &'static PluginInfo = if C == 1 { &MONO } else { &STEREO };

    fn new(config: &Config) -> Self {
        let info = Self::INFO;
        let ix = Ix::of(info);
        let sr = config.sample_rate;
        let smoother = |i: usize| {
            let p = param(info, i);
            Smoother::new(p.smoothing, sr as f32, p.default)
        };
        let mut v = Self {
            ix,
            sample_rate: sr,
            lfo: Phasor::new(1.5, sr),
            lamp: Lamp::new(sr, 0.5),
            speed: smoother(ix.speed),
            intensity: smoother(ix.intensity),
            wet: Smoother::new(Smoothing::Linear { ms: MODE_GLIDE_MS }, sr as f32, CHORUS_WET),
            output: Smoother::new(Smoothing::Linear { ms: 20.0 }, sr as f32, 1.0),
            stages: [[Allpass1::default(); 4]; C],
            fresh: true,
        };
        v.reset();
        v
    }

    fn reset(&mut self) {
        self.lfo.set_phase(0.0);
        // The oscillator starts at zero: the lamp half driven, at rest
        self.lamp.settle(current(0.0, 0.0));
        self.stages.iter_mut().flatten().for_each(Allpass1::reset);
        self.fresh = true;
    }

    fn process(&mut self, ctx: &mut Context<'_>) {
        let ix = self.ix;
        let rate = self.target_rate(ctx);
        let wet = if Mode::from_value(ctx.params.int(ix.mode)) == Mode::Vibrato { VIBRATO_WET } else { CHORUS_WET };
        let targets = [ctx.params.get(ix.intensity), wet, db_to_gain(ctx.params.get(ix.output))];
        let smoothers = [&mut self.intensity, &mut self.wet, &mut self.output];
        if self.fresh {
            self.speed.reset(rate);
            for (s, t) in smoothers.into_iter().zip(targets) {
                s.reset(t);
            }
            self.fresh = false;
        } else {
            self.speed.set_target(rate);
            for (s, t) in smoothers.into_iter().zip(targets) {
                s.set_target(t);
            }
        }

        let sr = self.sample_rate as f32;
        // Corner of stage k is 1 / (2π·R·C_k): its ratio to the sample rate
        let scale = CAPS.map(|c| 1.0 / (std::f32::consts::TAU * c * sr));
        for i in 0..ctx.frames {
            self.lfo.set_rate(f64::from(self.speed.next()), self.sample_rate);
            let phase = self.lfo.next() as f32;
            let intensity = self.intensity.next() * 0.01;
            let w = self.wet.next();
            let out = self.output.next();

            let r = resistance(self.lamp.process(current(sine(phase), intensity)));
            let g = scale.map(|s| warp(s / r));
            for (c, chain) in self.stages.iter_mut().enumerate() {
                let x = ctx.inputs.get(c).map_or(0.0, |s| s[i]);
                let mut y = x;
                for (stage, g) in chain.iter_mut().zip(g) {
                    stage.set_warped(g);
                    y = stage.process(y);
                }
                if let Some(o) = ctx.outputs.get_mut(c) {
                    o[i] = ((1.0 - w) * x + w * y) * out;
                }
            }
        }
        ctx.meters.set(ix.phase, self.lfo.phase() as f32);
    }
}
