//! The plugin: the note tracker, the voices' intervals in the key, two
//! shifted voices on one analysis, their delays, levels and pans.

use crate::info::{HARMONIZER, Harmony, Mode};
use orx_dsp::Smoother;
use orx_dsp::delay::DelayLine;
use orx_dsp::pitch::{self, Analysis, DETECT_EVERY, Voice};
use orx_dsp::reader::{Motion, Reader};
use orx_dsp::smooth::Glide;
use orx_dsp::xfade::equal_power;
use orx_plugin::{Config, Context, Param, Plugin, PluginInfo, PortKind};

/// A note the voices follow is kept while the pitch stays within this
/// many semitones of it (half a semitone plus a margin, so that vibrato
/// and a slightly sharp string do not flip it)
pub const KEEP_WITHIN: f64 = 0.7;
/// Detections in a row (5.3 ms apart at 48 kHz) a new note needs before
/// the voices follow it
pub const CONFIRM: u8 = 2;
/// Detections in a row a jump of whole octaves from the held note needs:
/// a pluck's attack often reads an octave off for a few detections, and
/// the harmony of the same pitch class is the same anyway
pub const OCTAVE_CONFIRM: u8 = 8;
/// How long the voices keep their interval once the pitch is lost, ms;
/// then they fade out until the next note
pub const HOLD_MS: f64 = 250.0;
/// Fade of the voices when the pitch is lost and found again, ms
pub const FADE_OUT_MS: f64 = 30.0;
pub const FADE_IN_MS: f64 = 10.0;
/// Fade of voice 2 when the voice count changes, ms
pub const VOICE_FADE_MS: f64 = 10.0;

/// Port indices
#[derive(Debug, Clone, Copy)]
struct Ix {
    key: usize,
    scale: usize,
    voices: usize,
    interval: [usize; 2],
    level: [usize; 2],
    pan: [usize; 2],
    detune: [usize; 2],
    delay: [usize; 2],
    dry: usize,
    glide: usize,
    mode: usize,
    note: usize,
    cents: usize,
    tracking: usize,
    shift: [usize; 2],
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

fn samples(ms: f64, rate: f64) -> usize {
    (ms * rate / 1000.0).round() as usize
}

/// The note the voices harmonise, from the analysis's pitch: kept within
/// [`KEEP_WITHIN`], changed after [`CONFIRM`] detections of another note
/// ([`OCTAVE_CONFIRM`] for the same note in another octave),
/// dropped [`HOLD_MS`] after the pitch is lost
#[derive(Debug, Clone, Copy)]
struct Tracker {
    held: Option<i32>,
    candidate: Option<i32>,
    count: u8,
    /// Detections without a pitch, and how many drop the note
    lost: usize,
    hold: usize,
}

impl Tracker {
    fn new(rate: f64) -> Self {
        let hold = (HOLD_MS * rate / 1000.0 / DETECT_EVERY as f64).ceil() as usize;
        Self { held: None, candidate: None, count: 0, lost: 0, hold: hold.max(1) }
    }

    fn reset(&mut self) {
        (self.held, self.candidate, self.count, self.lost) = (None, None, 0, 0);
    }

    /// One detection's pitch, a fractional MIDI note
    fn update(&mut self, pitch: Option<f64>) {
        let Some(p) = pitch else {
            self.candidate = None;
            self.lost += 1;
            if self.lost >= self.hold {
                self.held = None;
            }
            return;
        };
        self.lost = 0;
        if self.held.is_some_and(|h| (p - f64::from(h)).abs() <= KEEP_WITHIN) {
            self.candidate = None;
            return;
        }
        let nearest = p.round() as i32;
        if self.candidate == Some(nearest) {
            self.count = self.count.saturating_add(1);
        } else {
            self.candidate = Some(nearest);
            self.count = 1;
        }
        let octave_off = self.held.is_some_and(|h| (nearest - h) % 12 == 0);
        if self.count >= if octave_off { OCTAVE_CONFIRM } else { CONFIRM } {
            self.held = Some(nearest);
            self.candidate = None;
        }
    }
}

/// One harmony voice: a read head on the shared analysis at its interval,
/// then its delay, level and place
struct Part {
    head: Voice,
    /// Interval wanted, semitones, and the glide towards it
    target: f32,
    glide: Glide,
    detune: Smoother,
    level: Smoother,
    pan: Smoother,
    line: DelayLine,
    reader: Reader,
    /// Shift of the last ratio computed, and the ratio
    semis: f32,
    ratio: f64,
    /// Fade of the voice in and out with the voice count, and its step
    on: f32,
}

impl Part {
    fn new(rate: f64, ix: &Ix, k: usize) -> Self {
        let sr = rate as f32;
        let smoother = |i: usize| {
            let p = param(&HARMONIZER, i);
            Smoother::new(p.smoothing, sr, p.default)
        };
        let longest = samples(f64::from(crate::DELAY_MAX_MS), rate);
        Self {
            head: Voice::new(rate, pitch::TIGHT),
            target: 0.0,
            glide: Glide::new(6.0, sr, 0.0),
            detune: smoother(ix.detune[k]),
            level: smoother(ix.level[k]),
            pan: smoother(ix.pan[k]),
            line: DelayLine::new(longest + 1),
            reader: Reader::new(rate, 0.0, longest as f64),
            semis: 0.0,
            ratio: 1.0,
            on: 0.0,
        }
    }

    /// Back to a fresh start: centred head, empty delay at `delay`
    /// samples, the glide at the target
    fn restart(&mut self, delay: f64) {
        self.head.reset();
        self.line.reset();
        self.reader.snap(delay);
        self.glide.reset(self.target);
    }
}

/// OR Harmonizer
pub struct Harmonizer {
    ix: Ix,
    rate: f64,
    analysis: Analysis,
    /// Samples pushed since the last detection
    since: usize,
    tracker: Tracker,
    parts: [Part; 2],
    dry: Smoother,
    mode: Mode,
    /// Level of the voices: down when the pitch is lost, and its steps
    gate: f32,
    gate_in: f32,
    gate_out: f32,
    voice_step: f32,
    fresh: bool,
}

/// Settings of one block
#[derive(Debug, Clone, Copy)]
struct Settings {
    key: i32,
    harmony: Harmony,
    steps: [i32; 2],
    count: usize,
    delay: [f64; 2],
}

impl Harmonizer {
    fn settings(&self, ctx: &Context<'_>) -> Settings {
        let ix = self.ix;
        let delay = |k: usize| {
            let ms = f64::from(ctx.params.get(ix.delay[k]).clamp(0.0, crate::DELAY_MAX_MS));
            (ms * self.rate / 1000.0).round()
        };
        Settings {
            key: ctx.params.int(ix.key).clamp(0, 11),
            harmony: Harmony::from_value(ctx.params.int(ix.scale)),
            steps: [ctx.params.int(ix.interval[0]).clamp(-7, 7), ctx.params.int(ix.interval[1]).clamp(-7, 7)],
            count: if ctx.params.int(ix.voices) >= 2 { 2 } else { 1 },
            delay: [delay(0), delay(1)],
        }
    }

    /// Whether the voices sound: a note to harmonise, or fixed intervals
    fn voiced(&self, s: &Settings) -> bool {
        s.harmony == Harmony::Fixed || self.tracker.held.is_some()
    }

    /// The voices' intervals for the note held (kept while there is none)
    fn retarget(&mut self, s: &Settings) {
        let note = self.tracker.held;
        for (part, steps) in self.parts.iter_mut().zip(s.steps) {
            match (s.harmony, note) {
                (Harmony::Fixed, _) => part.target = s.harmony.shift(s.key, 0, steps) as f32,
                (_, Some(n)) => part.target = s.harmony.shift(s.key, n, steps) as f32,
                (_, None) => {}
            }
        }
    }
}

impl Plugin for Harmonizer {
    const INFO: &'static PluginInfo = &HARMONIZER;

    fn new(config: &Config) -> Self {
        let i = |s: &str| HARMONIZER.port_index(s).unwrap_or(usize::MAX);
        let ix = Ix {
            key: i("key"),
            scale: i("scale"),
            voices: i("voices"),
            interval: [i("v1_interval"), i("v2_interval")],
            level: [i("v1_level"), i("v2_level")],
            pan: [i("v1_pan"), i("v2_pan")],
            detune: [i("v1_detune"), i("v2_detune")],
            delay: [i("v1_delay"), i("v2_delay")],
            dry: i("dry"),
            glide: i("glide"),
            mode: i("mode"),
            note: i("note"),
            cents: i("cents"),
            tracking: i("tracking"),
            shift: [i("v1_shift"), i("v2_shift")],
        };
        let rate = config.sample_rate;
        let dry = param(&HARMONIZER, ix.dry);
        let step = |ms: f64| (1000.0 / (ms * rate)) as f32;
        Self {
            ix,
            rate,
            analysis: Analysis::new(rate),
            since: 0,
            tracker: Tracker::new(rate),
            parts: [Part::new(rate, &ix, 0), Part::new(rate, &ix, 1)],
            dry: Smoother::new(dry.smoothing, rate as f32, 0.01 * dry.default),
            mode: Mode::Tight,
            gate: 0.0,
            gate_in: step(FADE_IN_MS),
            gate_out: step(FADE_OUT_MS),
            voice_step: step(VOICE_FADE_MS),
            fresh: true,
        }
    }

    fn reset(&mut self) {
        self.analysis.reset();
        self.since = 0;
        self.tracker.reset();
        self.fresh = true;
    }

    fn process(&mut self, ctx: &mut Context<'_>) {
        let ix = self.ix;
        let s = self.settings(ctx);
        let mode = Mode::from_value(ctx.params.int(ix.mode));
        let dry = 0.01 * ctx.params.get(ix.dry);
        let glide = ctx.params.get(ix.glide).clamp(crate::GLIDE_MIN_MS, crate::GLIDE_MAX_MS);
        let sr = self.rate as f32;
        for (k, part) in self.parts.iter_mut().enumerate() {
            part.glide.set_time(glide, sr);
            let targets =
                [ctx.params.get(ix.detune[k]), 0.01 * ctx.params.get(ix.level[k]), 0.01 * ctx.params.get(ix.pan[k])];
            for (sm, t) in [&mut part.detune, &mut part.level, &mut part.pan].into_iter().zip(targets) {
                if self.fresh { sm.reset(t) } else { sm.set_target(t) }
            }
        }
        if self.fresh {
            self.fresh = false;
            self.dry.reset(dry);
            self.mode = mode;
            for part in self.parts.iter_mut() {
                part.target = 0.0;
            }
            self.retarget(&s);
            for (k, part) in self.parts.iter_mut().enumerate() {
                part.head.set_mode_now(shifter_mode(mode));
                part.restart(s.delay[k]);
                part.on = if k < s.count { 1.0 } else { 0.0 };
            }
            self.gate = if self.voiced(&s) { 1.0 } else { 0.0 };
        } else {
            self.dry.set_target(dry);
            if mode != self.mode {
                // Played: each head crossfades to its new centre
                self.mode = mode;
                for part in self.parts.iter_mut() {
                    part.head.set_mode(shifter_mode(mode));
                }
            }
            self.retarget(&s);
        }

        let (Some(input), [left, right, ..]) = (ctx.inputs.first(), &mut *ctx.outputs) else {
            return;
        };
        for i in 0..ctx.frames {
            let x = input.get(i).copied().filter(|x| x.is_finite()).unwrap_or(0.0);
            self.analysis.push(x);
            self.since += 1;
            if self.since >= DETECT_EVERY {
                self.since = 0;
                self.tracker.update(self.analysis.note());
                self.retarget(&s);
                if self.gate == 0.0 {
                    // Silent: start the next note at its interval, no glide
                    for part in self.parts.iter_mut() {
                        part.glide.reset(part.target);
                    }
                }
            }
            self.gate = if self.voiced(&s) {
                (self.gate + self.gate_in).min(1.0)
            } else {
                (self.gate - self.gate_out).max(0.0)
            };

            let (mut l, mut r) = (0.0f32, 0.0f32);
            for (k, part) in self.parts.iter_mut().enumerate() {
                let wanted = k < s.count;
                if !wanted && part.on == 0.0 {
                    continue;
                }
                if wanted && part.on == 0.0 {
                    part.restart(s.delay[k]);
                }
                part.on =
                    if wanted { (part.on + self.voice_step).min(1.0) } else { (part.on - self.voice_step).max(0.0) };
                let semis = part.glide.next(part.target) + 0.01 * part.detune.next();
                if semis != part.semis {
                    part.semis = semis;
                    part.ratio = (f64::from(semis) / 12.0).exp2();
                }
                let (wet, _) = part.head.process(&self.analysis, part.ratio);
                part.line.write(wet);
                part.reader.step(s.delay[k], Motion::Jump);
                let y = part.reader.read_whole(&part.line) * part.level.next() * part.on * self.gate;
                let (gl, gr) = equal_power(0.5 * (part.pan.next() + 1.0));
                l += gl * y;
                r += gr * y;
            }
            let d = self.dry.next() * x;
            left[i] = d + l;
            right[i] = d + r;
        }

        let held = self.tracker.held;
        ctx.meters.set(ix.note, held.map_or(0.0, |n| n.clamp(0, 127) as f32));
        let cents = match (held, self.analysis.note()) {
            (Some(n), Some(p)) => (100.0 * (p - f64::from(n))).clamp(-50.0, 50.0) as f32,
            _ => 0.0,
        };
        ctx.meters.set(ix.cents, cents);
        ctx.meters.set(ix.tracking, self.analysis.confidence());
        for (k, part) in self.parts.iter().enumerate() {
            ctx.meters.set(ix.shift[k], part.glide.value() + 0.01 * part.detune.current());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_attack_an_octave_off_does_not_move_the_note() {
        let mut t = Tracker::new(48_000.0);
        for _ in 0..CONFIRM {
            t.update(Some(55.0));
        }
        assert_eq!(t.held, Some(55));
        for _ in 1..OCTAVE_CONFIRM {
            t.update(Some(43.1));
        }
        assert_eq!(t.held, Some(55), "a short octave misread is ignored");
        t.update(Some(55.0));
        for _ in 0..CONFIRM {
            t.update(Some(57.0));
        }
        assert_eq!(t.held, Some(57), "another note follows quickly");
        for _ in 0..OCTAVE_CONFIRM {
            t.update(Some(69.0));
        }
        assert_eq!(t.held, Some(69), "a held octave jump is followed");
    }
}
