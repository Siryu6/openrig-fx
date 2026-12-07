//! The analog octaves: flip-flop dividers on the tracked fundamental, in
//! the manner of the classic analog octave pedals.
//!
//! Those pedals low-pass the guitar hard so that only the fundamental is
//! left, square it up with a comparator and clock a pair of flip-flops
//! with it: the first toggles once a period (a square at f/2), the
//! second once every two (f/4). The squares do not reach the output as
//! such: they switch the polarity of the filtered signal, which turns
//! every other period upside down, so the sub-octave keeps the note's
//! envelope and its round shape. When the note fades below the
//! comparator's hysteresis the flip-flops stop and the octaves die out.
//!
//! Here:
//!
//! - The low pass follows the note: a fourth-order Butterworth at 1.3
//!   times the fundamental found by the pitch analysis (`orx_dsp::pitch`),
//!   gliding between notes. The second harmonic comes out 15 dB under the
//!   fundamental, so a low string with a strong octave harmonic still
//!   gives one crossing per period, where a fixed filter tuned for the
//!   high strings would let it through.
//! - The comparator arms when the filtered signal rises past its
//!   hysteresis (a third of its own peak level, never under −54 dBFS)
//!   and fires at the next downward zero crossing. Switching the polarity
//!   exactly where the signal crosses zero leaves no step in the output:
//!   the analog circuit's switching edge, which a sampled signal would
//!   alias, is not there.
//! - A gate fades the octaves out (20 ms) once the comparator has not
//!   fired for two and a half periods of the last note, and back in
//!   (3 ms) on the next crossing, so the end of a note does not leak the
//!   filtered fundamental at its own pitch.
//! - The octave up is the filtered fundamental full-wave rectified, its
//!   DC removed: twice the frequency, the ringing octave of fuzz pedals.

use orx_dsp::filter::onepole::OnePole;
use orx_dsp::filter::swept::{SweptSvf, warp};
use orx_dsp::math::flush_tiny;
use orx_dsp::pitch::Analysis;

/// Cutoff of the tracking low pass over the fundamental
pub const TRACK_RATIO: f64 = 1.3;
/// Range of the tracking low pass, Hz
const TRACK_MIN_HZ: f64 = 45.0;
const TRACK_MAX_HZ: f64 = 1600.0;
/// Cutoff before any note is found, Hz
const TRACK_START_HZ: f64 = 300.0;
/// Time constant of the cutoff's glide, ms
const TRACK_GLIDE_MS: f64 = 10.0;
/// Damping of the two sections of a fourth-order Butterworth (1/Q)
const BUTTERWORTH_K: [f32; 2] = [1.847_759, 0.765_366_9];
/// High pass before the tracking, Hz
const RUMBLE_HZ: f64 = 30.0;
/// Hysteresis over the peak level of the filtered signal
pub const HYSTERESIS: f32 = 1.0 / 3.0;
/// Least hysteresis (−54 dBFS): quieter signals do not clock the
/// flip-flops
pub const FLOOR: f32 = 0.002;
/// Release of the peak level, ms
const PEAK_RELEASE_MS: f64 = 50.0;
/// The gate closes after this many periods without a crossing
const GATE_PERIODS: f64 = 2.5;
/// Gate hold range, ms
const GATE_MIN_MS: f64 = 10.0;
const GATE_MAX_MS: f64 = 50.0;
/// Gate times, ms
const GATE_OPEN_MS: f64 = 3.0;
const GATE_CLOSE_MS: f64 = 20.0;
/// Level of the octaves against the filtered fundamental: the
/// fundamental of a plucked string is about half its peak
pub const SUB_GAIN: f32 = 1.5;
/// Level of the octave up against the rectified fundamental (the second
/// harmonic of a rectified sine is 0.42 of its peak)
pub const UP_GAIN: f32 = 2.0;
/// High pass removing the rectifier's DC, Hz
const UP_DC_HZ: f64 = 40.0;

fn pole(ms: f64, rate: f64) -> f32 {
    (1.0 - (-1000.0 / (ms * rate)).exp()) as f32
}

/// The dividers and the rectifier
pub struct Divider {
    rate: f64,
    rumble: OnePole,
    track: [SweptSvf; 2],
    /// Cutoff of the tracking low pass now and its target, as `ln(f/fs)`
    ln_cut: f32,
    ln_target: f32,
    glide: f32,
    /// Warped cutoff of the tracking low pass
    g: f32,
    /// Peak level of the filtered signal and its release per sample
    peak: f32,
    release: f32,
    /// Previous filtered sample
    prev: f32,
    /// The comparator saw the signal above its hysteresis
    armed: bool,
    /// Polarities of the two flip-flops, ±1
    ff1: f32,
    ff2: f32,
    /// Samples since the comparator fired, and how long the gate holds
    since: usize,
    hold: usize,
    gate: f32,
    open: f32,
    close: f32,
    up_dc: OnePole,
}

/// One sample of the divider's outputs
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Octaves {
    pub sub1: f32,
    pub sub2: f32,
    pub up: f32,
}

impl Divider {
    pub fn new(rate: f64) -> Self {
        let mut d = Self {
            rate,
            rumble: OnePole::new(rate, RUMBLE_HZ),
            track: [SweptSvf::default(); 2],
            ln_cut: 0.0,
            ln_target: 0.0,
            glide: pole(TRACK_GLIDE_MS, rate),
            g: 0.0,
            peak: 0.0,
            release: (-1000.0 / (PEAK_RELEASE_MS * rate)).exp() as f32,
            prev: 0.0,
            armed: false,
            ff1: 1.0,
            ff2: 1.0,
            since: 0,
            hold: 0,
            gate: 0.0,
            open: pole(GATE_OPEN_MS, rate),
            close: pole(GATE_CLOSE_MS, rate),
            up_dc: OnePole::new(rate, UP_DC_HZ),
        };
        d.reset();
        d
    }

    pub fn reset(&mut self) {
        self.rumble.reset();
        for f in self.track.iter_mut() {
            f.reset();
        }
        self.ln_cut = (TRACK_START_HZ / self.rate).ln() as f32;
        self.ln_target = self.ln_cut;
        self.g = warp(self.ln_cut.exp());
        self.peak = 0.0;
        self.prev = 0.0;
        self.armed = false;
        self.ff1 = 1.0;
        self.ff2 = 1.0;
        self.hold = self.samples(GATE_MAX_MS);
        self.since = self.hold;
        self.gate = 0.0;
        self.up_dc.reset();
    }

    fn samples(&self, ms: f64) -> usize {
        (ms * 0.001 * self.rate).round() as usize
    }

    /// Follow the note found by the analysis (called once a block: the
    /// analysis updates every 256 samples)
    pub fn track(&mut self, a: &Analysis) {
        if let Some(f) = a.frequency() {
            let cut = (TRACK_RATIO * f).clamp(TRACK_MIN_HZ, TRACK_MAX_HZ);
            self.ln_target = (cut / self.rate).ln() as f32;
            let hold = GATE_PERIODS * 1000.0 / f;
            self.hold = self.samples(hold.clamp(GATE_MIN_MS, GATE_MAX_MS));
        }
    }

    /// Polarities of the two flip-flops now, ±1
    pub fn flip_flops(&self) -> (f32, f32) {
        (self.ff1, self.ff2)
    }

    /// Cutoff of the tracking low pass now, Hz
    pub fn cutoff(&self) -> f64 {
        f64::from(self.ln_cut).exp() * self.rate
    }

    #[inline]
    pub fn process(&mut self, x: f32) -> Octaves {
        if self.ln_cut != self.ln_target {
            let gap = self.ln_target - self.ln_cut;
            // Lands on the target once within a fiftieth of a cent, and
            // the coefficient stays put until the next note
            self.ln_cut = if gap.abs() < 1e-5 { self.ln_target } else { self.ln_cut + self.glide * gap };
            self.g = warp(self.ln_cut.exp());
        }
        let g = self.g;
        let low = self.rumble.highpass(x);
        let s = self.track.iter_mut().zip(BUTTERWORTH_K).fold(low, |v, (f, k)| f.process(v, g, k).low);

        self.peak = if s.abs() > self.peak { s.abs() } else { flush_tiny(self.peak * self.release) };
        let threshold = (HYSTERESIS * self.peak).max(FLOOR);
        if s > threshold {
            self.armed = true;
        }
        if self.armed && self.prev > 0.0 && s <= 0.0 {
            // Fire at the zero crossing: one toggle a period, the second
            // flip-flop clocked by the first one's rising edge
            self.armed = false;
            self.ff1 = -self.ff1;
            if self.ff1 > 0.0 {
                self.ff2 = -self.ff2;
            }
            self.since = 0;
        } else {
            self.since = self.since.saturating_add(1);
        }
        self.prev = s;

        let target = if self.since < self.hold { 1.0 } else { 0.0 };
        let rate = if target > self.gate { self.open } else { self.close };
        self.gate = flush_tiny(self.gate + rate * (target - self.gate));
        let sub = SUB_GAIN * self.gate * s;
        Octaves { sub1: sub * self.ff1, sub2: sub * self.ff2, up: UP_GAIN * self.up_dc.highpass(s.abs()) }
    }
}
