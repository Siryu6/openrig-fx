//! The flanger processor.

use crate::info::{FEEDBACK_MAX, MANUAL_MAX_MS, MONO, Mode, STEREO, Shape};
use orx_dsp::bbd;
use orx_dsp::delay::{DelayLine, SincReader};
use orx_dsp::env::LoopLimiter;
use orx_dsp::lfo::{Phasor, sine, triangle};
use orx_dsp::math::db_to_gain;
use orx_dsp::xfade::Fade;
use orx_dsp::{Smoother, Smoothing};
use orx_plugin::{Config, Context, Param, Plugin, PluginInfo, PortKind};

/// BBD sweep at full depth: a decade of delay above Manual
const SPAN_OCTAVES: f32 = core::f32::consts::LOG2_10;
/// The BBD line's anti-aliasing and reconstruction low passes, Hz: at
/// flanger delays a 1024-stage line is clocked far above the audio band,
/// so these filters set its bandwidth
pub const BBD_FILTER_HZ: f64 = 9_000.0;
/// Samples the thru-zero reference keeps beyond the longest Manual, so
/// the copy that leads the dry signal by Manual is still read from the
/// line (the sinc reader reads 3 samples back at least, after the one
/// sample a feedback loop needs)
const TZ_MARGIN: usize = 4;
/// Ceiling of what goes into a line, and the release of its limiter: far
/// above any playing level, it only acts on a runaway
const LOOP_CEILING: f32 = 2.0;
const LOOP_RELEASE_MS: f64 = 150.0;
/// Mode changes crossfade over this time
const MODE_FADE_MS: f64 = 10.0;
/// LFO shape changes glide over this time
const SHAPE_GLIDE_MS: f32 = 50.0;
/// Fastest LFO when synced to a fast tempo
const MAX_SYNC_RATE: f64 = 20.0;

/// Delay of the dry signal in thru-zero mode, samples: the latency
pub fn tz_reference(sample_rate: f64) -> usize {
    (f64::from(MANUAL_MAX_MS) * 0.001 * sample_rate).ceil() as usize + TZ_MARGIN
}

/// BBD delay for LFO value `w` in [-1, 1]: Manual, swept up by up to a
/// decade at full depth (`d` in [0, 1])
#[inline]
pub fn bbd_delay(manual: f32, d: f32, w: f32) -> f32 {
    manual * (SPAN_OCTAVES * d * 0.5 * (1.0 + w)).exp2()
}

/// Thru-zero offset of the copy behind the dry signal: Manual at the
/// bottom of the LFO, and at full depth −Manual at its top (it leads)
#[inline]
pub fn tz_offset(manual: f32, d: f32, w: f32) -> f32 {
    manual * (1.0 - d * (1.0 + w))
}

/// Port indices, found by symbol (they differ between the variants)
#[derive(Debug, Clone, Copy)]
struct Ix {
    rate: usize,
    sync: usize,
    depth: usize,
    manual: usize,
    feedback: usize,
    mix: usize,
    mode: usize,
    shape: usize,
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
            manual: i("manual"),
            feedback: i("feedback"),
            mix: i("mix"),
            mode: i("mode"),
            shape: i("shape"),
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

/// One channel's state
struct Channel {
    bbd: bbd::Line,
    bbd_limit: LoopLimiter,
    tz: DelayLine,
    tz_limit: LoopLimiter,
    /// The dry signal of the thru-zero voicing
    dry: DelayLine,
}

impl Channel {
    fn reset(&mut self) {
        self.bbd.reset();
        self.bbd_limit.reset();
        self.tz.reset();
        self.tz_limit.reset();
        self.dry.reset();
    }
}

/// OR Flanger with `C` channels (1 or 2)
pub struct Flanger<const C: usize> {
    ix: Ix,
    sample_rate: f64,
    /// Thru-zero reference delay (the latency in that mode), samples
    reference: usize,
    /// Delay the BBD path adds to its line at low frequencies, samples
    bbd_lag: f32,
    lfo: Phasor,
    sinc: SincReader,
    rate: Smoother,
    depth: Smoother,
    manual: Smoother,
    feedback: Smoother,
    mix: Smoother,
    output: Smoother,
    spread: Smoother,
    /// 0 for the triangle, 1 for the sine
    shape: Smoother,
    channels: [Channel; C],
    mode: Mode,
    /// Mode being faded out, while `fade` runs
    old_mode: Mode,
    fade: Fade,
    /// Smoothers snap to the parameters on the next block
    fresh: bool,
}

impl<const C: usize> Flanger<C> {
    /// LFO rate now: the tempo division when synced and the tempo known
    fn target_rate(&self, ctx: &Context<'_>) -> f32 {
        let free = ctx.params.get(self.ix.rate);
        orx_plugin::tempo::lfo_rate(ctx.params.int(self.ix.sync), ctx.position.bpm, free, MAX_SYNC_RATE)
    }
}

impl<const C: usize> Plugin for Flanger<C> {
    const INFO: &'static PluginInfo = if C == 1 { &MONO } else { &STEREO };

    fn new(config: &Config) -> Self {
        let info = Self::INFO;
        let ix = Ix::of(info);
        let sr = config.sample_rate;
        let smoother = |i: usize| {
            let p = param(info, i);
            Smoother::new(p.smoothing, sr as f32, p.default)
        };
        let reference = tz_reference(sr);
        let longest_ms = f64::from(MANUAL_MAX_MS) * 10.0 + 1.0;
        let longest = (longest_ms * 0.001 * sr).ceil() as usize + 8;
        let limiter = LoopLimiter::new(LOOP_CEILING, LOOP_RELEASE_MS, sr);
        let channels = core::array::from_fn(|_| Channel {
            bbd: bbd::Line::new(sr, longest, BBD_FILTER_HZ),
            bbd_limit: limiter,
            tz: DelayLine::new(2 * reference + 8),
            tz_limit: limiter,
            dry: DelayLine::new(reference + 1),
        });
        let mut f = Self {
            ix,
            sample_rate: sr,
            reference,
            bbd_lag: bbd::Line::group_delay(sr, BBD_FILTER_HZ) as f32,
            lfo: Phasor::new(0.25, sr),
            sinc: SincReader::new(),
            rate: smoother(ix.rate),
            depth: smoother(ix.depth),
            manual: smoother(ix.manual),
            feedback: smoother(ix.feedback),
            mix: smoother(ix.mix),
            output: Smoother::new(Smoothing::Linear { ms: 20.0 }, sr as f32, 1.0),
            spread: ix.spread.map_or(Smoother::new(Smoothing::None, sr as f32, 0.0), smoother),
            shape: Smoother::new(Smoothing::Linear { ms: SHAPE_GLIDE_MS }, sr as f32, 0.0),
            channels,
            mode: Mode::Bbd,
            old_mode: Mode::Bbd,
            fade: Fade::new((MODE_FADE_MS * 0.001 * sr) as usize, true),
            fresh: true,
        };
        f.reset();
        f
    }

    fn reset(&mut self) {
        self.lfo.set_phase(0.0);
        self.channels.iter_mut().for_each(Channel::reset);
        self.fade.finish();
        self.fresh = true;
    }

    fn latency(&self) -> u32 {
        if self.mode == Mode::ThruZero { self.reference as u32 } else { 0 }
    }

    fn max_latency(config: &Config) -> u32 {
        tz_reference(config.sample_rate) as u32
    }

    fn process(&mut self, ctx: &mut Context<'_>) {
        let ix = self.ix;
        let rate = self.target_rate(ctx);
        let mode = Mode::from_value(ctx.params.int(ix.mode));
        let sine_share = if Shape::from_value(ctx.params.int(ix.shape)) == Shape::Sine { 1.0 } else { 0.0 };
        let targets = [
            ctx.params.get(ix.depth),
            ctx.params.get(ix.manual),
            ctx.params.get(ix.feedback).clamp(-FEEDBACK_MAX, FEEDBACK_MAX),
            ctx.params.get(ix.mix),
            db_to_gain(ctx.params.get(ix.output)),
            ix.spread.map_or(0.0, |i| ctx.params.get(i)),
            sine_share,
        ];
        let smoothers = [
            &mut self.depth,
            &mut self.manual,
            &mut self.feedback,
            &mut self.mix,
            &mut self.output,
            &mut self.spread,
            &mut self.shape,
        ];
        if self.fresh {
            self.rate.reset(rate);
            for (s, t) in smoothers.into_iter().zip(targets) {
                s.reset(t);
            }
            self.mode = mode;
            self.old_mode = mode;
            self.fade.finish();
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
        let ms = (0.001 * sr) as f32;
        let reference = self.reference as f32;
        let sinc = &self.sinc;
        for i in 0..ctx.frames {
            self.lfo.set_rate(f64::from(self.rate.next()), sr);
            let phase = self.lfo.next() as f32;
            let d = self.depth.next() * 0.01;
            let manual = self.manual.next() * ms;
            let fb = self.feedback.next() * 0.01;
            // The line's input falls as the regeneration rises, keeping the
            // wet signal's power on a broad spectrum
            let into = (1.0 - fb * fb).sqrt();
            let m = self.mix.next() * 0.01;
            let out = self.output.next();
            let spread = self.spread.next() / 360.0;
            let s = self.shape.next();
            let fading = !self.fade.is_settled();
            let blend = if fading { self.fade.next() } else { 1.0 };

            for (c, ch) in self.channels.iter_mut().enumerate() {
                let x = ctx.inputs.get(c).map_or(0.0, |s| s[i]);
                let ph = if c == 1 { phase + spread } else { phase };
                let tri = triangle(ph);
                let w = tri + (sine(ph - ph.floor()) - tri) * s;

                // Both voicings always run, so a mode change finds them
                // settled. Each line is read before it is written (one
                // sample less), since its input carries the regeneration.
                let delay = bbd_delay(manual, d, w) - self.bbd_lag;
                let bbd = ch.bbd.read(delay - 1.0, |line, d| sinc.read(line, d));
                let u = into * x + fb * bbd;
                let g = ch.bbd_limit.gain(u.abs());
                ch.bbd.write(u * g, 0.0);

                let tz = sinc.read(&ch.tz, reference + tz_offset(manual, d, w) - 1.0);
                let u = into * x + fb * tz;
                let g = ch.tz_limit.gain(u.abs());
                ch.tz.write(u * g);
                ch.dry.write(x);
                let dry = ch.dry.read(self.reference);

                let voice = |mode: Mode| match mode {
                    Mode::Bbd => (1.0 - m) * x + m * bbd,
                    // Tape flanging: the copy is inverted, so the two
                    // cancel where they meet
                    Mode::ThruZero => (1.0 - m) * dry - m * tz,
                };
                let mut y = voice(self.mode);
                if fading {
                    let old = voice(self.old_mode);
                    y = old + (y - old) * blend;
                }
                if let Some(o) = ctx.outputs.get_mut(c) {
                    o[i] = y * out;
                }
            }
        }
        ctx.meters.set(ix.phase, self.lfo.phase() as f32);
    }
}
