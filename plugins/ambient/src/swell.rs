//! The swell: an envelope that drops to silence when a note is picked and
//! rises over the rise time, the auto-swell of the slow-attack pedals.
//!
//! Two detectors follow the input: its peak (instant attack, 30 ms
//! release) and a slow average of that peak (150 ms), what was ringing. A
//! note starts a swell when its peak passes the threshold and stands
//! 6 dB above the slow one; then the detector waits until the peak has
//! settled back (within 3 dB of the slow one) or gone quiet before it
//! takes another note, so a single pick never triggers twice.
//!
//! A swell from silence rises from 0 at once; over a ringing note, the
//! level first drops to 0 in 3 ms. The rise follows `sin²(π/2 · t/T)`:
//! no step at the start, half level at half the time, full level at the
//! rise time `T`, and no corner at the top. After 80 ms below the
//! threshold the level falls to 0 over 100 ms, ready for the next note.

/// A note stands this much above what was ringing (6 dB)
const JUMP: f32 = 2.0;
/// The detector takes a new note once the peak is back within 3 dB
const REARM: f32 = core::f32::consts::SQRT_2;
const PEAK_RELEASE_MS: f32 = 30.0;
const FLOOR_MS: f32 = 150.0;
const DUCK_MS: f32 = 3.0;
const QUIET_MS: f32 = 80.0;
const REST_MS: f32 = 100.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    /// Below the threshold: falling to silence, waiting for a note
    Rest,
    /// A note over a ringing one: dropping to silence first
    Duck,
    Rise,
    Open,
}

/// The swell envelope
pub(crate) struct Swell {
    peak: f32,
    peak_release: f32,
    floor: f32,
    floor_coef: f32,
    armed: bool,
    state: State,
    gain: f32,
    /// Progress of the rise, 0 to 1
    phase: f32,
    /// Samples below the threshold
    quiet: u32,
    quiet_limit: u32,
    duck_step: f32,
    rest_step: f32,
}

impl Swell {
    pub(crate) fn new(sample_rate: f32) -> Self {
        let per_ms = 0.001 * sample_rate;
        let mut s = Self {
            peak: 0.0,
            peak_release: (-1.0 / (PEAK_RELEASE_MS * per_ms)).exp(),
            floor: 0.0,
            floor_coef: 1.0 - (-1.0 / (FLOOR_MS * per_ms)).exp(),
            armed: true,
            state: State::Rest,
            gain: 0.0,
            phase: 0.0,
            quiet: 0,
            quiet_limit: (QUIET_MS * per_ms) as u32,
            duck_step: 1.0 / (DUCK_MS * per_ms),
            rest_step: 1.0 / (REST_MS * per_ms),
        };
        s.reset();
        s
    }

    pub(crate) fn reset(&mut self) {
        self.peak = 0.0;
        self.floor = 0.0;
        self.armed = true;
        self.state = State::Rest;
        self.gain = 0.0;
        self.phase = 0.0;
        self.quiet = self.quiet_limit;
    }

    /// Level now, 0 to 1
    pub(crate) fn gain(&self) -> f32 {
        self.gain
    }

    /// One sample: `level` is the input's magnitude, `threshold` the
    /// softest note that starts a swell (linear), `rise` the rise time in
    /// samples. Returns the level to apply.
    #[inline]
    pub(crate) fn next(&mut self, level: f32, threshold: f32, rise: f32) -> f32 {
        self.peak = if level > self.peak { level } else { self.peak * self.peak_release };
        self.floor += (self.peak - self.floor) * self.floor_coef;
        let above = self.peak > threshold;
        self.quiet = if above { 0 } else { self.quiet.saturating_add(1) };

        if self.armed && above && self.peak > JUMP * self.floor {
            self.armed = false;
            if self.gain > 0.0 {
                self.state = State::Duck;
            } else {
                self.state = State::Rise;
                self.phase = 0.0;
            }
        } else if !self.armed && (!above || self.peak < REARM * self.floor) {
            self.armed = true;
        }
        if self.quiet >= self.quiet_limit {
            self.state = State::Rest;
        }

        match self.state {
            State::Rest => self.gain = (self.gain - self.rest_step).max(0.0),
            State::Duck => {
                self.gain -= self.duck_step;
                if self.gain <= 0.0 {
                    self.gain = 0.0;
                    self.phase = 0.0;
                    self.state = State::Rise;
                }
            }
            State::Rise => {
                self.phase += 1.0 / rise.max(1.0);
                if self.phase >= 1.0 {
                    self.phase = 1.0;
                    self.state = State::Open;
                    self.gain = 1.0;
                } else {
                    let s = orx_dsp::math::sin_turns(0.25 * self.phase);
                    // Never down on float rounding near the top
                    self.gain = (s * s).clamp(self.gain, 1.0);
                }
            }
            State::Open => self.gain = 1.0,
        }
        self.gain
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    #[test]
    fn a_note_from_silence_rises_over_the_rise_time() {
        let mut s = Swell::new(SR);
        let rise = 0.5 * SR;
        for _ in 0..4800 {
            assert_eq!(s.next(0.0, 0.01, rise), 0.0);
        }
        let gains: Vec<f32> = (0..30_000).map(|_| s.next(0.3, 0.01, rise)).collect();
        assert!(gains[0] < 1e-6);
        assert!((gains[12_000 - 1] - 0.5).abs() < 1e-3, "{}", gains[11_999]);
        let top = gains.iter().position(|g| *g == 1.0).expect("full level");
        assert!(top.abs_diff(24_000 - 1) <= 1, "{top}");
        let bad = gains.windows(2).position(|w| w[1] < w[0]);
        assert!(bad.is_none(), "{bad:?} {:?}", bad.map(|b| &gains[b.saturating_sub(2)..b + 3]));
    }

    #[test]
    fn a_sustained_note_triggers_once_and_a_new_pick_again() {
        let mut s = Swell::new(SR);
        let rise = 0.1 * SR;
        for _ in 0..24_000 {
            s.next(0.3, 0.01, rise);
        }
        assert_eq!(s.gain(), 1.0);
        // A pick twice as loud over the ringing note: down to silence
        // within 3 ms, then up again
        let g: Vec<f32> = (0..9600).map(|_| s.next(0.9, 0.01, rise)).collect();
        let bottom = g.iter().position(|v| *v == 0.0).expect("ducked");
        assert!(bottom <= (0.003 * SR) as usize + 1, "{bottom}");
        assert!(g[bottom + (0.05 * SR) as usize] > 0.45);
        // Nothing below the threshold starts a swell
        let mut s = Swell::new(SR);
        assert!((0..9600).all(|_| s.next(0.005, 0.01, rise) == 0.0));
    }
}
