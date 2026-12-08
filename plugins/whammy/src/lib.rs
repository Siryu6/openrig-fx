//! OR Whammy: pitch bends on an expression pedal, in the manner of the
//! classic whammy pedals.
//!
//! - The pedal moves the shift from the heel interval to the toe interval
//!   in equal semitones, through a glide of two one-pole lags (so a
//!   stepped pedal or a footswitch bends on an S-curve).
//! - The shift is OR Drop's time-domain shifter (`orx_dsp::pitch`): the
//!   guitar's own waveform resampled and spliced one detected period at a
//!   time. One shifter reaches an octave up; past it, two run in series,
//!   each taking half the interval, at twice the latency.
//! - Mix with the guitar delayed by the same latency, so harmonies and
//!   detune stay in phase; Tight (6 ms) and Quality (14 ms) modes, the
//!   latency reported to the host; meters of the bend now, the note
//!   tracked and how clearly.

mod info;
mod whammy;

pub use info::{DETUNE, GLIDE_MAX_MS, GLIDE_MIN_MS, INTERVAL, Mode, WHAMMY};
pub use whammy::{ONE_STAGE, REBUILD_FADE_MS, Whammy};
