//! The chorus processor.

use crate::info::{MONO, Mode, STEREO};
use orx_dsp::adaa::{Adaa1, Tanh};
use orx_dsp::bbd::Compander;
use orx_dsp::delay::DelayLine;
use orx_dsp::filter::svf::{Svf, SvfCoeffs};
use orx_dsp::lfo::{Phasor, triangle};
use orx_dsp::math::db_to_gain;
use orx_dsp::noise::Rng;
use orx_dsp::xfade::Fade;
use orx_dsp::{Smoother, Smoothing};
use orx_plugin::{Config, Context, Param, Plugin, PluginInfo, PortKind};

/// Centre of the sweep and its largest excursion either side, ms
const CENTER_MS: f64 = 7.0;
const SWEEP_MS: f64 = 3.0;
/// The BBD line's anti-aliasing and reconstruction low passes, Hz
const BBD_FILTER_HZ: f64 = 7_000.0;
/// Level into the line's saturation (its headroom, relative to full scale)
const BBD_DRIVE: f32 = 0.5;
/// Hiss inside the compander, peak (−60 dBFS)
const BBD_NOISE: f32 = 1e-3;
/// Tone: wet low pass from 1 kHz at 0 % to 16 kHz at 100 %
const TONE_LOW_HZ: f64 = 1_000.0;
const TONE_RATIO: f64 = 16.0;
/// Mode changes crossfade over this time
const MODE_FADE_MS: f64 = 10.0;
/// Fastest LFO when synced to a fast tempo
const MAX_SYNC_RATE: f64 = 20.0;

/// Port indices, found by symbol (they differ between the variants)
#[derive(Debug, Clone, Copy)]
struct Ix {
    rate: usize,
    sync: usize,
    depth: usize,
    mix: usize,
    tone: usize,
    mode: usize,
    noise: usize,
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
            mix: i("mix"),
            tone: i("tone"),
            mode: i("mode"),
            noise: i("noise"),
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

/// Wet low pass of a tone setting (percent)
fn tone_coeffs(sample_rate: f64, tone: f32) -> SvfCoeffs {
    let t = f64::from(tone.clamp(0.0, 100.0)) * 0.01;
    SvfCoeffs::lowpass(sample_rate, TONE_LOW_HZ * TONE_RATIO.powf(t))
}

/// The bucket-brigade path of one channel
struct Bbd {
    line: DelayLine,
    compander: Compander,
    pre: Svf,
    post: Svf,
    saturation: Adaa1,
}

impl Bbd {
    fn reset(&mut self) {
        self.line.reset();
        self.compander.reset();
        self.pre.reset();
        self.post.reset();
        self.saturation.reset();
    }

    /// Into the line: compressed and band-limited, plus its hiss
    #[inline]
    fn write(&mut self, x: f32, hiss: f32) {
        let c = self.compander.compress(self.pre.process(x));
        self.line.write(c + hiss);
    }

    /// Out of the line at `d` samples: its headroom, reconstruction, expansion
    #[inline]
    fn read(&mut self, d: f32) -> f32 {
        let u = self.line.read_hermite(d);
        let s = self.saturation.process(&Tanh, u * BBD_DRIVE) * (1.0 / BBD_DRIVE);
        self.compander.expand(self.post.process(s))
    }
}

/// One channel's state
struct Channel {
    clean: DelayLine,
    bbd: Bbd,
    tone: Svf,
}

/// OR Chorus with `C` channels (1 or 2)
pub struct Chorus<const C: usize> {
    ix: Ix,
    sample_rate: f64,
    lfo: Phasor,
    rate: Smoother,
    depth: Smoother,
    mix: Smoother,
    tone: Smoother,
    noise: Smoother,
    output: Smoother,
    spread: Smoother,
    channels: [Channel; C],
    rng: Rng,
    mode: Mode,
    /// Mode being faded out, while `fade` runs
    old_mode: Mode,
    fade: Fade,
    /// Smoothers snap to the parameters on the next block
    fresh: bool,
}

impl<const C: usize> Chorus<C> {
    /// LFO rate now: the tempo division when synced and the tempo known
    fn target_rate(&self, ctx: &Context<'_>) -> f32 {
        match orx_plugin::tempo::seconds(ctx.params.int(self.ix.sync), ctx.position.bpm) {
            Some(period) => (1.0 / period).clamp(0.01, MAX_SYNC_RATE) as f32,
            None => ctx.params.get(self.ix.rate),
        }
    }

    fn set_tone(&mut self, tone: f32) {
        let c = tone_coeffs(self.sample_rate, tone);
        for ch in self.channels.iter_mut() {
            ch.tone.set(c);
        }
    }
}

impl<const C: usize> Plugin for Chorus<C> {
    const INFO: &'static PluginInfo = if C == 1 { &MONO } else { &STEREO };

    fn new(config: &Config) -> Self {
        let info = Self::INFO;
        let ix = Ix::of(info);
        let sr = config.sample_rate;
        let smoother = |i: usize| {
            let p = param(info, i);
            Smoother::new(p.smoothing, sr as f32, p.default)
        };
        let longest = ((CENTER_MS + SWEEP_MS + 1.0) * 0.001 * sr).ceil() as usize + 4;
        let tone = smoother(ix.tone);
        let channels = core::array::from_fn(|_| Channel {
            clean: DelayLine::new(longest),
            bbd: Bbd {
                line: DelayLine::new(longest),
                compander: Compander::new(sr),
                pre: Svf::new(SvfCoeffs::lowpass(sr, BBD_FILTER_HZ)),
                post: Svf::new(SvfCoeffs::lowpass(sr, BBD_FILTER_HZ)),
                saturation: Adaa1::default(),
            },
            tone: Svf::new(tone_coeffs(sr, tone.current())),
        });
        let mut c = Self {
            ix,
            sample_rate: sr,
            lfo: Phasor::new(0.8, sr),
            rate: smoother(ix.rate),
            depth: smoother(ix.depth),
            mix: smoother(ix.mix),
            tone,
            noise: Smoother::new(Smoothing::Linear { ms: 20.0 }, sr as f32, 0.0),
            output: Smoother::new(Smoothing::Linear { ms: 20.0 }, sr as f32, 1.0),
            spread: ix.spread.map_or(Smoother::new(Smoothing::None, sr as f32, 0.0), smoother),
            channels,
            rng: Rng::new(0x5eed),
            mode: Mode::Bbd,
            old_mode: Mode::Bbd,
            fade: Fade::new((MODE_FADE_MS * 0.001 * sr) as usize, true),
            fresh: true,
        };
        c.reset();
        c
    }

    fn reset(&mut self) {
        self.lfo.set_phase(0.0);
        for ch in self.channels.iter_mut() {
            ch.clean.reset();
            ch.bbd.reset();
            ch.tone.reset();
        }
        self.rng = Rng::new(0x5eed);
        self.fade.finish();
        self.fresh = true;
    }

    fn process(&mut self, ctx: &mut Context<'_>) {
        let ix = self.ix;
        let rate = self.target_rate(ctx);
        let mode = Mode::from_value(ctx.params.int(ix.mode));
        let targets = [
            ctx.params.get(ix.depth),
            ctx.params.get(ix.mix),
            ctx.params.get(ix.tone),
            if ctx.params.on(ix.noise) { BBD_NOISE } else { 0.0 },
            db_to_gain(ctx.params.get(ix.output)),
            ix.spread.map_or(0.0, |i| ctx.params.get(i)),
        ];
        let smoothers =
            [&mut self.depth, &mut self.mix, &mut self.tone, &mut self.noise, &mut self.output, &mut self.spread];
        if self.fresh {
            self.rate.reset(rate);
            for (s, t) in smoothers.into_iter().zip(targets) {
                s.reset(t);
            }
            self.mode = mode;
            self.old_mode = mode;
            self.fade.finish();
            let t = self.tone.current();
            self.set_tone(t);
            self.fresh = false;
        } else {
            self.rate.set_target(rate);
            for (s, t) in smoothers.into_iter().zip(targets) {
                s.set_target(t);
            }
            if mode != self.mode {
                self.old_mode = self.mode;
                self.mode = mode;
                self.fade = Fade::new((MODE_FADE_MS * 0.001 * self.sample_rate) as usize, false);
                self.fade.set(true);
            }
        }

        let sr = self.sample_rate;
        let center = (CENTER_MS * 0.001 * sr) as f32;
        let sweep = (SWEEP_MS * 0.001 * sr) as f32;
        for i in 0..ctx.frames {
            self.lfo.set_rate(f64::from(self.rate.next()), sr);
            let phase = self.lfo.next() as f32;
            let excursion = sweep * self.depth.next() * 0.01;
            let m = self.mix.next() * 0.01;
            let norm = 1.0 / ((1.0 - m) * (1.0 - m) + m * m).sqrt();
            let (dry, wet) = ((1.0 - m) * norm, m * norm);
            let hiss = self.noise.next();
            let out = self.output.next();
            let spread = self.spread.next() / 360.0;
            if !self.tone.is_settled() {
                let t = self.tone.next();
                self.set_tone(t);
            }
            let fading = !self.fade.is_settled();
            let blend = if fading { self.fade.next() } else { 1.0 };

            for c in 0..C {
                let x = ctx.inputs.get(c).map_or(0.0, |s| s[i]);
                let noise = hiss * self.rng.bipolar();
                let ch = &mut self.channels[c];
                let ph = if c == 1 { phase + spread } else { phase };
                let d = center + excursion * triangle(ph);
                // Both paths always run, so a mode change finds them settled
                ch.clean.write(x);
                ch.bbd.write(x, noise);
                let clean = ch.clean.read_hermite(d);
                let bbd = ch.bbd.read(d);
                let pick = |mode: Mode| if mode == Mode::Clean { clean } else { bbd };
                let mut v = pick(self.mode);
                if fading {
                    let old = pick(self.old_mode);
                    v = old + (v - old) * blend;
                }
                let y = dry * x + wet * ch.tone.process(v);
                if let Some(o) = ctx.outputs.get_mut(c) {
                    o[i] = y * out;
                }
            }
        }
        ctx.meters.set(ix.phase, self.lfo.phase() as f32);
    }
}
