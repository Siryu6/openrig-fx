//! OR Harmonizer: intelligent (diatonic) harmonies, in the manner of the
//! harmony pedals and the studio harmonizers.
//!
//! - The guitar's pitch comes from OR Drop's analysis (`orx_dsp::pitch`);
//!   the note it is on is kept while the pitch stays within 0.7 semitone
//!   of it, and changed once another note has been detected twice in a
//!   row (about 11 ms), so vibrato and bends do not make the voices
//!   warble.
//! - Each voice's interval is a number of steps of the scale of the key
//!   (`orx_dsp::scale`): a 3rd above is major on some notes and minor on
//!   others, as the key has it. A note outside the scale is harmonised
//!   like the nearest scale note (the one below on a tie), moved by as
//!   many semitones. Fixed intervals need no tracking.
//! - The voices are read heads on the one analysis, gliding to their new
//!   interval on a note change; each has a detune, a delay, a level and a
//!   place in the stereo field. With no pitch (a chord, noise, silence)
//!   they keep their interval for 250 ms, then fade out until the next
//!   note.
//! - The guitar itself goes straight through, never delayed (no latency
//!   reported); the voices come 6 ms (Tight) or 14 ms (Quality) later,
//!   plus their own delay.

mod harmonizer;
mod info;

pub use harmonizer::{
    CONFIRM, FADE_IN_MS, FADE_OUT_MS, HOLD_MS, Harmonizer, KEEP_WITHIN, OCTAVE_CONFIRM, VOICE_FADE_MS,
};
pub use info::{DELAY_MAX_MS, DETUNE, GLIDE_MAX_MS, GLIDE_MIN_MS, HARMONIZER, Harmony, Mode};
