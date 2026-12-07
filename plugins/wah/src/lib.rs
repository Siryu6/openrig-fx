//! OR Wah: the expression-pedal wah of the classic inductor pedals.
//!
//! The pedal turns a potentiometer that sets how much of a resonant
//! circuit's output (an inductor and a capacitor in a transistor's
//! feedback) comes back to its input: a peak sweeps from about 350 Hz
//! with the heel down to 2.2 kHz with the toe down. Along the way the
//! peak changes shape: in the classic pedal it is narrow and tall at the
//! heel (Q about 8) and opens up toward the toe (Q about 2), which is the
//! "oo" to "ah" of the vowel the effect is named after.
//!
//! The model is behavioural, fitted to the published measurements of
//! that circuit rather than solved node by node: one state variable
//! filter (`orx_dsp::filter::swept::SweptSvf`) whose centre, Q and level
//! follow the pedal every sample:
//!
//! - centre `heel·(toe/heel)^p`, equal octaves along the travel `p`;
//! - Q `resonance·ratio^(½ − p)`, the resonance control being the Q in
//!   the middle and the voicing's ratio the Q at the heel over the toe
//!   (4 for Vintage, 1.5 for Modern);
//! - the band pass's peak level `level·√Q`, tilted by a few dB from heel
//!   to toe, with Modern adding the filter's low pass output under it so
//!   the bass stays.
//!
//! The pedal position is smoothed by two one-pole lags in series (6 ms
//! each, `orx_dsp::smooth::Glide`): the 128 steps of a MIDI expression
//! pedal become a smooth sweep, and a jump becomes an S-curve. The
//! filter's state is its integrators', so it can move every sample at
//! any Q without zipper noise. Every other control glides on a log scale,
//! and the output is identical whatever the host's block size.

mod info;
mod wah;

pub use info::{Voicing, WAH};
pub use wah::{PEDAL_GLIDE_MS, VOICES, Voice, Wah};
