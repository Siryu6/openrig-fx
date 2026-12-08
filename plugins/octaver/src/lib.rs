//! OR Octaver: octaves below and above the guitar, the analog way and the
//! polyphonic way.
//!
//! - Analog: flip-flops dividing the tracked fundamental by two and four,
//!   switching the polarity of the filtered signal (see [`analog`]), and
//!   a full-wave rectifier for the octave up. No latency; single notes.
//! - Poly: one pitch analysis (`orx_dsp::pitch::Analysis`) and three
//!   voices on it (`orx_dsp::pitch::Voice`) at ratios ½, ¼ and 2: OR
//!   Drop's time-domain shifter, whose output is always the guitar's own
//!   waveform resampled and spliced, so chords come through. 6 ms of
//!   latency, reported to the host; the direct signal is delayed alike so
//!   the octaves stay in phase with it.
//! - Direct, Oct −1, Oct −2 and Oct +1 levels, a tone low pass on the
//!   octaves, a 20 ms crossfade between the modes, and meters of the note
//!   tracked and how clearly.

pub mod analog;
mod info;
mod octaver;

pub use info::{Mode, OCTAVER};
pub use octaver::{MODE_FADE_MS, Octaver, POLY_MODE, RATIOS};
