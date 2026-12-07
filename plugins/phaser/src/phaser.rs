//! The phaser processor.

use crate::info::{MONO, Mode, STEREO};
use orx_dsp::filter::allpass::{Allpass1, warp};
use orx_dsp::filter::onepole::OnePole;
use orx_dsp::lfo::{Phasor, triangle};
use orx_dsp::math::db_to_gain;
use orx_dsp::xfade::Fade;
use orx_dsp::{Smoother, Smoothing};
use orx_plugin::{Config, Context, Param, Plugin, PluginInfo, PortKind};

/// Modern sweep: centre and full width (100 Hz to 4 kHz), even in octaves
pub(crate) const MODERN_CENTER_HZ: f32 = 632.455_5;
pub(crate) const MODERN_OCTAVES: f32 = 5.321_928;
/// Script sweep: centre and half width, linear in hertz (160 Hz to 1.6 kHz)
pub(crate) const SCRIPT_CENTER_HZ: f32 = 880.0;
pub(crate) const SCRIPT_HALF_HZ: f32 = 720.0;
/// Script stages
const SCRIPT_STAGES: usize = 4;
/// Most Modern stages, and the stage counts the taps offer
const MAX_STAGES: usize = 12;
const TAPS: [usize; 4] = [4, 6, 8, 12];
/// High pass in the feedback path: the stages' phase is near zero at low
/// frequencies, where feedback would otherwise only boost the bass
const FEEDBACK_HIGH_PASS_HZ: f64 = 150.0;
/// Mode and stage changes crossfade over this time
const SWITCH_MS: f64 = 10.0;
/// Fastest LFO when synced to a fast tempo
const MAX_SYNC_RATE: f64 = 20.0;

/// Port indices, found by symbol (they differ between the variants)
#[derive(Debug, Clone, Copy)]
struct Ix {
    rate: usize,
    sync: usize,
    depth: usize,
    feedback: usize,
    stages: usize,
    mode: usize,
    mix: usize,
    output: usize,
    spread: Option<usize>,
    phase: usize,
}

impl Ix {
    fn of(info: &PluginInfo) -> Self {
        let i = |s: &str| info.port_index(s).unwrap_or(usize::MAX);
        Self {
            rate: i("rate"),
            sync: i("sync"),
            depth: i("depth"),
            feedback: i("feedback"),
            stages: i("stages"),
            mode: i("mode"),
            mix: i("mix"),
            output: i("output"),
            spread: info.port_index("spread"),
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

/// Tap of a stage count (the nearest one offered)
fn tap(stages: i32) -> usize {
    TAPS.iter().position(|t| stages <= *t as i32).unwrap_or(TAPS.len() - 1)
}

/// What the wet signal is made of
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Voice {
    mode: Mode,
    /// Index in [`TAPS`]
    tap: usize,
}

/// Corner of the stages for an LFO value `w` in [-1, 1] at depth `d`
#[inline]
pub(crate) fn script_corner(w: f32, d: f32) -> f32 {
    SCRIPT_CENTER_HZ + SCRIPT_HALF_HZ * d * w
}

#[inline]
pub(crate) fn modern_corner(w: f32, d: f32) -> f32 {
    MODERN_CENTER_HZ * (0.5 * MODERN_OCTAVES * d * w).exp2()
}

/// One channel's state
#[derive(Debug, Clone, Copy, Default)]
struct Channel {
    script: [Allpass1; SCRIPT_STAGES],
    modern: [Allpass1; MAX_STAGES],
    /// Modern output of the last sample, fed back
    last: f32,
    feedback_filter: OnePole,
}

impl Channel {
    fn reset(&mut self) {
        self.script.iter_mut().for_each(Allpass1::reset);
        self.modern.iter_mut().for_each(Allpass1::reset);
        self.last = 0.0;
        self.feedback_filter.reset();
    }
}

/// OR Phaser with `C` channels (1 or 2)
pub struct Phaser<const C: usize> {
    ix: Ix,
    sample_rate: f64,
    lfo: Phasor,
    rate: Smoother,
    depth: Smoother,
    feedback: Smoother,
    mix: Smoother,
    output: Smoother,
    spread: Smoother,
    channels: [Channel; C],
    voice: Voice,
    /// Voice being faded out, while `fade` runs
    old_voice: Voice,
    fade: Fade,
    /// Smoothers snap to the parameters on the next block
    fresh: bool,
}

impl<const C: usize> Phaser<C> {
    /// LFO rate now: the tempo division when synced and the tempo known
    fn target_rate(&self, ctx: &Context<'_>) -> f32 {
        match orx_plugin::tempo::seconds(ctx.params.int(self.ix.sync), ctx.position.bpm) {
            Some(period) => (1.0 / period).clamp(0.01, MAX_SYNC_RATE) as f32,
            None => ctx.params.get(self.ix.rate),
        }
    }
}

impl<const C: usize> Plugin for Phaser<C> {
    const INFO: &'static PluginInfo = if C == 1 { &MONO } else { &STEREO };

    fn new(config: &Config) -> Self {
        let info = Self::INFO;
        let ix = Ix::of(info);
        let sr = config.sample_rate;
        let smoother = |i: usize| {
            let p = param(info, i);
            Smoother::new(p.smoothing, sr as f32, p.default)
        };
        let channel = Channel { feedback_filter: OnePole::new(sr, FEEDBACK_HIGH_PASS_HZ), ..Channel::default() };
        let voice = Voice { mode: Mode::Modern, tap: 0 };
        let mut p = Self {
            ix,
            sample_rate: sr,
            lfo: Phasor::new(0.5, sr),
            rate: smoother(ix.rate),
            depth: smoother(ix.depth),
            feedback: smoother(ix.feedback),
            mix: smoother(ix.mix),
            output: Smoother::new(Smoothing::Linear { ms: 20.0 }, sr as f32, 1.0),
            spread: ix.spread.map_or(Smoother::new(Smoothing::None, sr as f32, 0.0), smoother),
            channels: [channel; C],
            voice,
            old_voice: voice,
            fade: Fade::new((SWITCH_MS * 0.001 * sr) as usize, true),
            fresh: true,
        };
        p.reset();
        p
    }

    fn reset(&mut self) {
        self.lfo.set_phase(0.0);
        self.channels.iter_mut().for_each(Channel::reset);
        self.fade.finish();
        self.fresh = true;
    }

    fn process(&mut self, ctx: &mut Context<'_>) {
        let ix = self.ix;
        let rate = self.target_rate(ctx);
        let voice = Voice { mode: Mode::from_value(ctx.params.int(ix.mode)), tap: tap(ctx.params.int(ix.stages)) };
        let targets = [
            ctx.params.get(ix.depth),
            ctx.params.get(ix.feedback),
            ctx.params.get(ix.mix),
            db_to_gain(ctx.params.get(ix.output)),
            ix.spread.map_or(0.0, |i| ctx.params.get(i)),
        ];
        let smoothers = [&mut self.depth, &mut self.feedback, &mut self.mix, &mut self.output, &mut self.spread];
        if self.fresh {
            self.rate.reset(rate);
            for (s, t) in smoothers.into_iter().zip(targets) {
                s.reset(t);
            }
            self.voice = voice;
            self.old_voice = voice;
            self.fade.finish();
            self.fresh = false;
        } else {
            self.rate.set_target(rate);
            for (s, t) in smoothers.into_iter().zip(targets) {
                s.set_target(t);
            }
            if voice != self.voice {
                // A switch during a fade starts a new one from the voice it was heading to
                self.old_voice = self.voice;
                self.voice = voice;
                self.fade = Fade::new((SWITCH_MS * 0.001 * self.sample_rate) as usize, false);
                self.fade.set(true);
            }
        }

        let sr = self.sample_rate as f32;
        let (voice, old) = (self.voice, self.old_voice);
        for i in 0..ctx.frames {
            self.lfo.set_rate(f64::from(self.rate.next()), self.sample_rate);
            let phase = self.lfo.next() as f32;
            let d = self.depth.next() * 0.01;
            let fb = self.feedback.next() * 0.01;
            let m = self.mix.next() * 0.01;
            let out = self.output.next();
            let spread = self.spread.next() / 360.0;
            let fading = !self.fade.is_settled();
            let blend = if fading { self.fade.next() } else { 1.0 };

            for (c, ch) in self.channels.iter_mut().enumerate() {
                let x = ctx.inputs.get(c).map_or(0.0, |s| s[i]);
                let w = triangle(if c == 1 { phase + spread } else { phase });

                // Both voicings always run, so a switch finds them settled
                let g = warp(script_corner(w, d) / sr);
                let mut script = x;
                for stage in ch.script.iter_mut() {
                    stage.set_warped(g);
                    script = stage.process(script);
                }

                let g = warp(modern_corner(w, d) / sr);
                let mut u = x + fb * ch.feedback_filter.highpass(ch.last);
                let mut taps = [0.0; TAPS.len()];
                let mut next = 0;
                for (k, stage) in ch.modern.iter_mut().enumerate() {
                    stage.set_warped(g);
                    u = stage.process(u);
                    if k + 1 == TAPS[next] {
                        taps[next] = u;
                        next = (next + 1).min(TAPS.len() - 1);
                    }
                }
                let modern = taps[old.tap] + (taps[voice.tap] - taps[old.tap]) * blend;
                ch.last = modern;

                let wet_of = |v: Voice| if v.mode == Mode::Script { script } else { taps[v.tap] };
                let wet = if fading {
                    let a = wet_of(old);
                    a + (wet_of(voice) - a) * blend
                } else {
                    wet_of(voice)
                };
                if let Some(o) = ctx.outputs.get_mut(c) {
                    o[i] = ((1.0 - m) * x + m * wet) * out;
                }
            }
        }
        ctx.meters.set(ix.phase, self.lfo.phase() as f32);
    }
}
