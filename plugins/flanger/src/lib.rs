//! OR Flanger: a short delay swept by an LFO and mixed with the dry
//! signal, so the comb of notches it makes moves up and down the
//! spectrum: the jet sweep of the analog flangers, or tape flanging
//! through zero.
//!
//! Two voicings share the LFO:
//!
//! - **BBD**: the bucket-brigade flanger. The delay is Manual at the
//!   bottom of the LFO and sweeps up by up to a decade at full depth,
//!   `d = manual · 10^(depth · (1 + w)/2)`, even in octaves as a swept BBD
//!   clock makes it, so the notches (at `(k + ½)/d` with the dry signal)
//!   glide at an even musical pace. The line is `orx_dsp::bbd::Line`, the
//!   chorus's: a 2:1 compander, anti-aliasing and reconstruction low
//!   passes (9 kHz here: at flanger delays the clock is far above the
//!   audio band) and the line's headroom. The delay the filters add at low
//!   frequencies is taken off the line, so the notches sit where Manual
//!   says. No latency.
//! - **Thru-zero**: tape flanging. The dry signal is delayed by 5 ms (the
//!   latency, reported to the host) and the inverted copy moves around
//!   it: `Manual` behind at the bottom of the LFO and, at full depth,
//!   `Manual` ahead at the top, `τ = manual · (1 − depth · (1 + w))`.
//!   Where the two meet they cancel, the dramatic hollow moment of two
//!   tape machines in sync; the notches sit at `k/τ` and run off to the
//!   top of the spectrum as `τ` goes through zero. The line is full band.
//!
//! Regeneration feeds the delayed signal back into its line, from −95 %
//! (hollow) to +95 % (metallic, ringing on the peaks); the line's input
//! is lowered by `√(1 − fb²)` so the wet signal keeps its power as the
//! peaks sharpen. A limiter on what goes into each line (immediate
//! attack, ceiling at +6 dBFS) holds the loop if anything ever pushes it,
//! and is idle at playing levels.
//!
//! Lines are read with an 8-point windowed sinc (`orx_dsp::delay::
//! SincReader`), flat within 0.13 dB to a third of the sample rate at
//! any fraction: with Hermite, the high notches and the regenerated peaks
//! would pulse each time the slow sweep crosses a sample at short
//! delays. The LFO is a triangle or a sine (gliding between them), every
//! control is smoothed per sample, both voicings always run so a mode
//! change crossfades in 10 ms, and the output does not depend on the
//! host's block size. The stereo version runs one flanger per channel,
//! the right LFO `spread` degrees after the left.

mod flanger;
mod info;

pub use flanger::Flanger;
pub use info::{MONO, Mode, STEREO, Shape};

/// OR Flanger, mono in and out
pub type Mono = Flanger<1>;
/// OR Flanger Stereo: one flanger per channel, LFO spread between them
pub type Stereo = Flanger<2>;

/// Closed forms of the sweep, for the tests
pub mod sweep {
    pub use crate::flanger::{BBD_FILTER_HZ, bbd_delay, tz_offset, tz_reference};
}
