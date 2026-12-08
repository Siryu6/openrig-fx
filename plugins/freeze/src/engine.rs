//! The spectral freeze: capture, layers and their fades, resynthesis.
//!
//! A press analyses the last `n` samples played (three Hann frames an
//! eighth of a frame apart, ending at the press): the magnitude of each
//! bin, its phase, and its frequency from the phase advance between the
//! frames. A layer is that spectrum held forever: every quarter frame, the
//! sum of the layers, each at its gain, is turned back into a windowed
//! frame and overlap-added, and each bin's phase moves on by the frequency
//! of its spectral peak (identity phase locking; plus a random step per
//! peak, the texture). A steady partial thus goes on exactly as played, at
//! its pitch and level, with nothing that repeats: there is no loop, so no
//! seam.
//!
//! Gains are evaluated at the centre of each frame and the overlap-add
//! interpolates them (frames are crossfaded by their windows), so fades
//! and layer changes are smooth by construction. When a layer is
//! captured, the frames that would already overlap the press are
//! synthesised too, so the freeze starts at the press with no warm-up.
//! The first frame continues the captured one in time (phases advanced
//! from the capture to the frame), so the freeze picks up the note in
//! phase with what was playing.

use crate::info::{MAX_LAYERS, SPECTRUM_BINS};
use orx_dsp::alloc;
use orx_dsp::fft::{Complex, RealFft};
use orx_dsp::math::db_to_gain;
use orx_dsp::noise::Rng;
use orx_dsp::spectral::{self, Analyzer, Bins, History, OverlapAdd};

/// Analysis frames per capture and their spacing (a fraction of a frame)
const CAPTURE_FRAMES: usize = 3;
const CAPTURE_HOP_DIVISOR: usize = 8;
/// Frame length at 48 kHz, seconds: 85 ms, 11.7 Hz bins, enough to
/// resolve the partials of a low E
const FRAME_S: f64 = 0.085;
/// Level below which a released layer is let go (-90 dB): 1.5 release
/// times after the release
const RELEASE_END: f64 = 1.5;
/// Hops between two resets of the held bins to their magnitudes
const RENORMALIZE_HOPS: u32 = 64;

/// Frame length for a sample rate: a power of two near 85 ms
pub fn frame_len(sample_rate: f64) -> usize {
    ((sample_rate * FRAME_S).round().max(256.0) as usize).next_power_of_two()
}

/// A gain that glides between two values with a raised-cosine shape
#[derive(Debug, Clone, Copy)]
struct Glide {
    from: f64,
    to: f64,
    start: u64,
    len: f64,
}

impl Glide {
    const UNITY: Glide = Glide { from: 1.0, to: 1.0, start: 0, len: 0.0 };

    fn at(&self, t: u64) -> f64 {
        if t <= self.start {
            return self.from;
        }
        let u = (t - self.start) as f64 / self.len.max(1.0);
        if u >= 1.0 {
            return self.to;
        }
        let s = 0.5 - 0.5 * (core::f64::consts::PI * u).cos();
        self.from + (self.to - self.from) * s
    }

    fn done(&self, t: u64) -> bool {
        t >= self.start + self.len as u64
    }
}

/// One frozen spectrum
struct Layer {
    active: bool,
    magnitude: Box<[f32]>,
    /// Each bin at the start of the next frame (magnitude and phase)
    value: Box<[Complex]>,
    /// Rotation of each bin per hop: its frequency
    turn: Box<[Complex]>,
    /// Hops since the values were last set back to their magnitudes
    hops: u32,
    /// Region (peak) of each bin: the bins of a region move together
    region: Box<[u16]>,
    regions: usize,
    /// Press time and attack length, samples
    pressed: u64,
    attack: f64,
    /// Release time and length (time to fall 60 dB), samples
    released: Option<(u64, f64)>,
    level: Glide,
    /// Capture counter (age)
    order: u64,
    /// Gain of the last frame
    gain: f32,
}

impl Layer {
    fn new(bins: usize) -> Self {
        Self {
            active: false,
            magnitude: alloc::zeroed(bins),
            value: alloc::filled(bins),
            turn: alloc::filled(bins),
            hops: 0,
            region: alloc::filled(bins),
            regions: 1,
            pressed: 0,
            attack: 0.0,
            released: None,
            level: Glide::UNITY,
            order: 0,
            gain: 0.0,
        }
    }

    /// Gain at time `t`, and whether the layer is over by then
    fn gain_at(&self, t: u64) -> (f64, bool) {
        let attack = if t <= self.pressed {
            0.0
        } else {
            let u = ((t - self.pressed) as f64 / self.attack.max(1.0)).min(1.0);
            (core::f64::consts::FRAC_PI_2 * u).sin()
        };
        let (release, released_over) = match self.released {
            Some((r, len)) if t > r => {
                let d = (t - r) as f64 / len.max(1.0);
                (10f64.powf(-3.0 * d), d >= RELEASE_END)
            }
            _ => (1.0, false),
        };
        let faded_out = self.level.to == 0.0 && self.level.done(t);
        (attack * release * self.level.at(t), released_over || faded_out)
    }

    /// Held: neither released nor fading out
    fn held(&self) -> bool {
        self.active && self.released.is_none() && self.level.to > 0.0
    }
}

/// The freeze engine of one channel
pub struct Engine {
    sample_rate: f64,
    n: usize,
    hop: usize,
    history: History,
    analyzer: Analyzer,
    captured: Bins,
    /// Peak bins of the capture, then the random rotation of each region
    peaks: Box<[usize]>,
    steps: Box<[Complex]>,
    fft: RealFft,
    /// Synthesis window over the sum of the squared windows
    window: Box<[f32]>,
    sum: Box<[Complex]>,
    frame: Box<[f32]>,
    ola: OverlapAdd,
    /// Tone curve per bin and the Tone value it was drawn for
    tone: Box<[f32]>,
    tone_value: f32,
    tone_target: f32,
    layers: [Layer; MAX_LAYERS],
    captures: u64,
    rng: Rng,
    texture: f32,
    /// Gain making up for the level the texture takes
    texture_gain: f32,
    /// Time of the next sample, samples since the start
    now: u64,
    /// Samples before the next frame
    until_hop: usize,
    /// A release due later (time, length in samples)
    pending: Option<(u64, f64)>,
    /// FFT bin range of each value of the spectrum stream
    bands: [(usize, usize); SPECTRUM_BINS],
}

impl Engine {
    pub fn new(sample_rate: f64) -> Self {
        let n = frame_len(sample_rate);
        let analyzer = Analyzer::new(n);
        let bins = analyzer.bins();
        let window = spectral::hann(n);
        let window = alloc::from_fn(n, |i| window[i] / spectral::HANN_SQUARED_SUM_QUARTER);
        let mut bands = [(0, 0); SPECTRUM_BINS];
        let bin_hz = sample_rate / n as f64;
        for (b, band) in bands.iter_mut().enumerate() {
            let edge = |i: usize| 20.0 * 1000f64.powf(i as f64 / SPECTRUM_BINS as f64);
            let (lo, hi) = (edge(b) / bin_hz, edge(b + 1) / bin_hz);
            let centre = ((lo * hi).sqrt().round() as usize).clamp(1, bins - 2);
            let (lo, hi) = ((lo.ceil() as usize).max(1), (hi.floor() as usize).min(bins - 2));
            *band = if lo <= hi { (lo, hi) } else { (centre, centre) };
        }
        Self {
            sample_rate,
            n,
            hop: n / 4,
            history: History::new(n + (CAPTURE_FRAMES - 1) * n / CAPTURE_HOP_DIVISOR),
            captured: Bins::new(bins),
            peaks: alloc::filled(bins),
            steps: alloc::filled(bins),
            analyzer,
            fft: RealFft::new(n),
            window,
            sum: alloc::filled(bins),
            frame: alloc::zeroed(n),
            ola: OverlapAdd::new(n),
            tone: alloc::from_fn(bins, |_| 1.0),
            tone_value: 0.0,
            tone_target: 0.0,
            layers: core::array::from_fn(|_| Layer::new(bins)),
            captures: 0,
            rng: Rng::new(0x5EED_F00D),
            texture: 0.0,
            texture_gain: 1.0,
            now: 0,
            until_hop: 0,
            pending: None,
            bands,
        }
    }

    /// Frame length, samples
    pub fn frame_len(&self) -> usize {
        self.n
    }

    /// Time of the next sample, samples since the start
    pub fn now(&self) -> u64 {
        self.now
    }

    pub fn reset(&mut self) {
        self.history.reset();
        self.ola.reset();
        for l in &mut self.layers {
            l.active = false;
        }
        self.captures = 0;
        self.rng = Rng::new(0x5EED_F00D);
        self.now = 0;
        self.until_hop = 0;
        self.pending = None;
    }

    /// Texture, 0 to 1: the random phase step per hop, up to half a turn
    pub fn set_texture(&mut self, texture: f32) {
        let texture = texture.clamp(0.0, 1.0);
        if texture != self.texture {
            self.texture = texture;
            self.texture_gain = texture_gain(0.5 * f64::from(texture)) as f32;
        }
    }

    /// Tone, -1 (darkest) to 1 (thinnest); applied from the next frame
    pub fn set_tone(&mut self, tone: f32) {
        self.tone_target = tone.clamp(-1.0, 1.0);
    }

    /// Samples from milliseconds
    fn samples(&self, ms: f32) -> f64 {
        f64::from(ms.max(0.0)) * 1e-3 * self.sample_rate
    }

    /// A layer is held (not released)
    pub fn holding(&self) -> bool {
        self.layers.iter().any(Layer::held)
    }

    /// Layers held now
    pub fn held(&self) -> usize {
        self.layers.iter().filter(|l| l.held()).count()
    }

    /// Gain of the loudest layer in the last frame
    pub fn loudest(&self) -> f32 {
        self.layers.iter().filter(|l| l.active).map(|l| l.gain).fold(0.0, f32::max)
    }

    /// Release every held layer at time `at` (now or later in the block),
    /// fading 60 dB over `release_ms`
    pub fn release_at(&mut self, at: u64, release_ms: f32) {
        let len = self.samples(release_ms).max(1.0);
        if at <= self.now {
            self.release(at, len);
        } else {
            self.pending = Some((at, len));
        }
    }

    fn release(&mut self, at: u64, len: f64) {
        for l in self.layers.iter_mut().filter(|l| l.held() && l.pressed <= at) {
            l.released = Some((at, len));
        }
    }

    fn apply_pending(&mut self) {
        if let Some((at, len)) = self.pending
            && at <= self.now
        {
            self.pending = None;
            self.release(at, len);
        }
    }

    /// Freeze what was played just before now. With `layer`, the layers
    /// held lose `decay_db` over the attack; without, they fade out over
    /// it.
    pub fn capture(&mut self, attack_ms: f32, layer: bool, decay_db: f32) {
        self.apply_pending();
        let now = self.now;
        let attack = self.samples(attack_ms).max(1.0);
        let duck = if layer { f64::from(db_to_gain(-decay_db.max(0.0))) } else { 0.0 };
        for l in self.layers.iter_mut().filter(|l| l.held()) {
            let from = l.level.at(now);
            l.level = Glide { from, to: from * duck, start: now, len: attack };
        }

        // A free slot, or the quietest (then the oldest)
        let slot = self.layers.iter().position(|l| !l.active).unwrap_or_else(|| {
            let mut best = 0;
            for (i, l) in self.layers.iter().enumerate() {
                let b = &self.layers[best];
                if l.gain < b.gain || (l.gain == b.gain && l.order < b.order) {
                    best = i;
                }
            }
            best
        });

        let (n, hop) = (self.n, self.hop);
        self.analyzer.analyze(&self.history, CAPTURE_FRAMES, n / CAPTURE_HOP_DIVISOR, &mut self.captured);
        // The captured frame starts n samples before now; the next frame
        // starts in `until_hop`
        let first = now + self.until_hop as u64;
        let since = (first + n as u64 - now) as f64;
        self.captures += 1;
        let peaks = find_peaks(&self.captured.magnitude, &mut self.peaks);
        let Some(l) = self.layers.get_mut(slot) else {
            return;
        };
        assign_regions(&self.captured.magnitude, self.peaks.get(..peaks).unwrap_or(&[]), &mut l.region);
        l.regions = peaks.max(1);
        let last = l.magnitude.len() - 1;
        let bins = self.captured.magnitude.iter().zip(&*self.captured.phase);
        let layer_bins = l.magnitude.iter_mut().zip(l.value.iter_mut()).zip(l.turn.iter_mut()).zip(&*l.region);
        for (k, ((((m, v), turn), r), (cm, cp))) in layer_bins.zip(bins).enumerate() {
            // No DC and no Nyquist in the frozen sound
            *m = if k == 0 || k == last { 0.0 } else { *cm };
            // Every bin moves at the frequency of its peak (identity phase
            // locking): the estimate of a bin far from its peak aliases
            let peak = if peaks == 0 { k } else { self.peaks.get(usize::from(*r)).copied().unwrap_or(k) };
            let f = self.captured.frequency.get(peak).copied().unwrap_or(0.0);
            *v = Complex::from_polar_turns(*m, spectral::wrap_turns(f64::from(*cp) + f * since) as f32);
            let a = core::f64::consts::TAU * f * hop as f64;
            *turn = Complex::new(a.cos() as f32, a.sin() as f32);
        }
        l.hops = 0;
        l.active = true;
        l.pressed = now;
        l.attack = attack;
        l.released = None;
        l.level = Glide::UNITY;
        l.order = self.captures;
        l.gain = 0.0;

        // The frames before `first` that overlap the press
        self.update_tone();
        for back in 1..4usize {
            let start = first as i64 - (back * hop) as i64;
            if start + n as i64 <= now as i64 {
                break;
            }
            let Some(l) = self.layers.get(slot) else {
                break;
            };
            let centre = (start + (n / 2) as i64).max(0) as u64;
            let gain = l.gain_at(centre).0 as f32;
            if gain <= 0.0 {
                continue;
            }
            for ((s, v), turn) in self.sum.iter_mut().zip(&*l.value).zip(&*l.turn) {
                let mut z = v.scale(gain);
                for _ in 0..back {
                    z = z.mul(turn.conj());
                }
                *s = z;
            }
            self.render((start - now as i64) as isize);
        }
    }

    fn update_tone(&mut self) {
        if self.tone_target == self.tone_value {
            return;
        }
        self.tone_value = self.tone_target;
        let t = f64::from(self.tone_value);
        let bin_hz = self.sample_rate / self.n as f64;
        // Twelve dB per octave either way: a low pass from 20 kHz down to
        // 400 Hz, or a high pass from 20 Hz up to 800 Hz
        let low_pass = 20_000.0 * (400.0f64 / 20_000.0).powf((-t).max(0.0));
        let high_pass = 20.0 * 40f64.powf(t.max(0.0));
        for (k, g) in self.tone.iter_mut().enumerate() {
            let f = (k as f64 * bin_hz).max(1.0);
            *g = if t < 0.0 {
                (1.0 / (1.0 + (f / low_pass).powi(4)).sqrt()) as f32
            } else if t > 0.0 {
                (1.0 / (1.0 + (high_pass / f).powi(4)).sqrt()) as f32
            } else {
                1.0
            };
        }
    }

    /// Turn `sum` into a windowed frame (through the tone) and add it at
    /// `start` samples from now
    fn render(&mut self, start: isize) {
        for (s, g) in self.sum.iter_mut().zip(&*self.tone) {
            *s = s.scale(*g);
        }
        self.fft.inverse(&self.sum, &mut self.frame);
        for (x, w) in self.frame.iter_mut().zip(&*self.window) {
            *x *= w;
        }
        self.ola.add(start, &self.frame);
    }

    /// The frame starting now: every layer at its gain at the frame centre
    fn synthesize(&mut self) {
        self.apply_pending();
        if !self.layers.iter().any(|l| l.active) {
            return;
        }
        self.update_tone();
        let centre = self.now + (self.n / 2) as u64;
        let jitter = 0.5 * self.texture;
        let make_up = self.texture_gain;
        self.sum.fill(Complex::ZERO);
        let mut any = false;
        for l in self.layers.iter_mut().filter(|l| l.active) {
            let (gain, over) = l.gain_at(centre);
            if over {
                l.active = false;
                l.gain = 0.0;
                continue;
            }
            let gain = gain as f32;
            l.gain = gain;
            any = true;
            if jitter > 0.0 {
                // Each region (a partial and its lobe) takes its own random
                // step, the same for all its bins: the partials drift apart
                // but each keeps its shape
                for step in self.steps.iter_mut().take(l.regions) {
                    *step = Complex::from_polar_turns(1.0, jitter * self.rng.bipolar());
                }
                let gain = gain * make_up;
                let bins = self.sum.iter_mut().zip(l.value.iter_mut()).zip(&*l.turn).zip(&*l.region);
                for (((s, v), turn), r) in bins {
                    *s = s.add(v.scale(gain));
                    let step = self.steps.get(usize::from(*r)).copied().unwrap_or(Complex::new(1.0, 0.0));
                    *v = v.mul(turn.mul(step));
                }
            } else {
                for ((s, v), turn) in self.sum.iter_mut().zip(l.value.iter_mut()).zip(&*l.turn) {
                    *s = s.add(v.scale(gain));
                    *v = v.mul(*turn);
                }
            }
            // Rounding makes the rotated values creep off their magnitudes
            // (about 1e-7 a hop): set them back now and then
            l.hops += 1;
            if l.hops >= RENORMALIZE_HOPS {
                l.hops = 0;
                for (v, m) in l.value.iter_mut().zip(&*l.magnitude) {
                    let norm = v.norm();
                    if norm > 0.0 {
                        *v = v.scale(m / norm);
                    }
                }
            }
        }
        if any {
            self.render(0);
        }
    }

    /// One sample in, one sample of the frozen sound out
    #[inline]
    pub fn tick(&mut self, x: f32) -> f32 {
        if self.until_hop == 0 {
            self.synthesize();
            self.until_hop = self.hop;
        }
        self.history.push(x);
        self.until_hop -= 1;
        self.now += 1;
        self.ola.next()
    }

    /// Spectrum of the sound held, dBFS on the stream's log-spaced bands:
    /// in each band, the loudest bin with its two neighbours (their power
    /// over 1.5 is a Hann-windowed sine's level wherever it falls between
    /// bins, within 0.1 dB)
    pub fn spectrum(&self, out: &mut [f32]) {
        // A full-scale sine peaks at n/4 under the Hann window
        let full = self.n as f32 / 4.0;
        let power = |k: usize| -> f32 {
            let tone = self.tone.get(k).copied().unwrap_or(0.0);
            let held: f32 = self
                .layers
                .iter()
                .filter(|l| l.active)
                .map(|l| (l.gain * l.magnitude.get(k).copied().unwrap_or(0.0)).powi(2))
                .sum();
            held * tone * tone
        };
        for (y, (lo, hi)) in out.iter_mut().zip(self.bands.iter()) {
            let peak = (*lo..=*hi).map(|k| (k, power(k))).fold((*lo, -1.0), |m, b| if b.1 > m.1 { b } else { m }).0;
            let lobe = power(peak.saturating_sub(1)) + power(peak) + power(peak + 1);
            *y = orx_dsp::math::gain_to_db((lobe / spectral::HANN_SQUARED_SUM_QUARTER).sqrt() / full).max(-120.0);
        }
    }
}

/// Peaks of a spectrum into `out`: bins louder than the two on each side
/// (a Hann main lobe), so that sidelobes are no peaks. Returns how many.
fn find_peaks(magnitude: &[f32], out: &mut [usize]) -> usize {
    let mut count = 0;
    let len = magnitude.len();
    for k in 1..len.saturating_sub(1) {
        let m = magnitude[k];
        let lo = k.saturating_sub(2);
        let hi = (k + 2).min(len - 1);
        let louder = (lo..=hi).all(|j| j == k || if j < k { magnitude[j] < m } else { magnitude[j] <= m });
        if m > 0.0
            && louder
            && let Some(slot) = out.get_mut(count)
        {
            *slot = k;
            count += 1;
        }
    }
    count
}

/// Region of each bin: the index of its peak, the regions split at the
/// quietest bin between two peaks
fn assign_regions(magnitude: &[f32], peaks: &[usize], region: &mut [u16]) {
    region.fill(0);
    for (i, pair) in peaks.windows(2).enumerate() {
        let (a, b) = (pair[0], pair[1]);
        let mut split = a + 1;
        for k in a + 1..b {
            if magnitude[k] < magnitude[split] {
                split = k;
            }
        }
        for r in region.iter_mut().skip(split) {
            *r = (i + 1) as u16;
        }
    }
}

/// Gain that keeps the level of a partial whose phase takes a random step
/// of up to `±step` turns per hop. Frames overlap four times, each weighted
/// by its squared window; two frames `d` hops apart are correlated by
/// `χ^d`, `χ = sinc(2π·step)`, so the power is the mean over a hop of
/// `Σ w_j²·w_l²·χ^|j-l|` over the power without steps.
fn texture_gain(step: f64) -> f64 {
    let x = core::f64::consts::TAU * step;
    let chi = if x < 1e-9 { 1.0 } else { x.sin() / x };
    const POINTS: usize = 64;
    let mut power = 0.0;
    for i in 0..POINTS {
        let u = (i as f64 + 0.5) / POINTS as f64;
        // Squared windows of the four frames overlapping this point
        let w: [f64; 4] = core::array::from_fn(|j| {
            let h = 0.5 - 0.5 * (core::f64::consts::TAU * (u + j as f64) / 4.0).cos();
            h * h / f64::from(spectral::HANN_SQUARED_SUM_QUARTER)
        });
        for (j, a) in w.iter().enumerate() {
            for (l, b) in w.iter().enumerate() {
                power += a * b * chi.powi(j.abs_diff(l) as i32);
            }
        }
    }
    (power / POINTS as f64).max(1e-6).sqrt().recip()
}
