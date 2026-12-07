//! OR Chorus: a delay line swept by a triangle LFO, mixed with the dry
//! signal.
//!
//! The delay is `7 ms + 3 ms · depth · tri(φ)`: at the default rate of
//! 0.8 Hz and half depth the pitch wanders by ±8 cents, the subtle
//! shimmer of the classic compact choruses; at full depth and 10 Hz it is
//! a wide vibrato. The line is read with a 4-point Hermite interpolator,
//! flat enough for a moving read head.
//!
//! Two voicings share the line's timing:
//!
//! - **BBD**: the bucket-brigade chorus of the late 1970s pedals. The wet
//!   path goes through a 2:1 compander (`orx_dsp::bbd::Compander`), the
//!   line's anti-aliasing and reconstruction filters (two second-order
//!   low passes at 7 kHz: at chorus delays a 1024-stage line is clocked
//!   above 50 kHz, so its own band is out of the way and these filters
//!   are what darkens the sound) and a gentle saturation of the line's
//!   limited headroom (first-order anti-aliased `tanh`). Optional hiss,
//!   off by default, is added inside the compander, so it rides under
//!   the playing and falls away with it.
//! - **Clean**: the same sweep from a plain delay line, full band.
//!
//! Tone is a low pass on the wet signal, 1 to 16 kHz. Mix moves from dry
//! to wet at constant power (`dry = (1 − m)/n`, `wet = m/n`,
//! `n = √((1 − m)² + m²)`): 50 % is the classic equal blend, 100 % a
//! vibrato, 0 % is bit-transparent. The stereo version runs one voice per
//! channel, the right LFO `spread` degrees after the left.
//!
//! Both voicings always run, so a mode change crossfades in 10 ms
//! between two settled paths; every parameter is smoothed per sample and
//! the output is identical whatever the host's block size. The LFO
//! follows the host tempo when a note value is chosen.

mod chorus;
mod info;

pub use chorus::Chorus;
pub use info::{MONO, STEREO};

/// OR Chorus, mono in and out
pub type Mono = Chorus<1>;
/// OR Chorus Stereo: one voice per channel, LFO spread between them
pub type Stereo = Chorus<2>;
