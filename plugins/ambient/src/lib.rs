//! OR Shimmer and OR Swell: two ambient reverbs on one engine.
//!
//! Both play the same lush reverb: a pre-delay, then the eight-line
//! feedback delay network OR Hall uses for its late reverb
//! (`orx_dsp::fdn`), in a space between Hall's hall and its cathedral,
//! with the decay in seconds, Tone setting how much faster the highs die,
//! slow modulation of the lines and a low cut on the reverb. Mix keeps the
//! dry at unity up to 50 %. Bypassed, the input fades out and the tail
//! rings out over the dry signal; the plugin stops once less than
//! −100 dBFS is left in its loop. Zero latency.
//!
//! - OR Shimmer puts a pitch shifter inside the loop (see `engine`): on
//!   two of the eight lines, a share of what recirculates is replaced,
//!   at equal power, by itself shifted an octave up (a fifth up, an
//!   octave down). The Householder mix spreads it through the tail and
//!   every pass shifts again, so a note climbs octave after octave as it
//!   fades. The shifter is OR Drop's (`orx_dsp::pitch`), in its long
//!   mode; its latency lengthens nothing, the lines it sits in are
//!   shortened by as much. The signal it gets is band limited (80 Hz to a
//!   fifth of the sample rate) so an octave up never folds over the
//!   Nyquist frequency and an octave down never piles up rumble.
//! - OR Swell fades in what goes into the reverb after each picked note
//!   (see `swell`), so the tail grows into a pad without the attack;
//!   with Swell on All, the dry note swells too.

mod engine;
mod info;
mod plugins;
mod swell;

pub use info::{
    LOW_CUT_OFF, MAX_DECAY_S, MAX_PREDELAY_MS, MAX_RISE_MS, MIN_DECAY_S, MIN_RISE_MS, SHIMMER, SWELL, Target,
};
pub use plugins::{Shimmer, Swell, threshold};
