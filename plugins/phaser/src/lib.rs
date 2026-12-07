//! OR Phaser: a chain of first-order all-pass stages swept by a triangle
//! LFO, mixed with the dry signal.
//!
//! Each stage passes every frequency at unity gain and turns its phase
//! from 0° to −180°, −90° at its corner. Through `N` stages, the wet
//! signal is in antiphase with the dry one where the total reaches an odd
//! multiple of 180°: at `fc · tan(90° · k / N)` for odd `k`, so two
//! notches per four stages. The stages are designed with the bilinear
//! transform (`orx_dsp::filter::allpass`), so the notches land exactly
//! where the analog circuit puts them; all the stages of a chain share
//! one corner, warped once per sample.
//!
//! Two voicings:
//!
//! - **Script**: the four-stage phaser of the mid 1970s compact pedals.
//!   No feedback, and a sweep linear in hertz (the corner moves from
//!   160 Hz to 1.6 kHz), so it lingers high and dives through the lows.
//! - **Modern**: 4, 6, 8 or 12 stages, feedback and a sweep even in
//!   octaves, 100 Hz to 4 kHz. Feedback adds the stages' output back to
//!   their input, which raises peaks between the notches and sharpens
//!   them; it goes through a 150 Hz high pass, since all-pass stages are
//!   in phase at low frequencies, where feedback would only swell the
//!   bass. Up to 85 % the loop stays well clear of instability.
//!
//! The Modern chain is a single run of 12 stages with taps after 4, 6, 8
//! and 12; the Script chain runs beside it. Both always run, so a change
//! of mode or stage count crossfades in 10 ms between settled signals.
//! Mix is linear (50 % gives the deepest notches, 100 % a phase
//! vibrato), 0 % is bit-transparent. Every parameter is smoothed per
//! sample and the output is identical whatever the host's block size.
//! The stereo version runs one chain per channel, the right LFO `spread`
//! degrees after the left; the LFO follows the host tempo when a note
//! value is chosen.

mod info;
mod phaser;

pub use info::{MONO, STEREO};
pub use phaser::Phaser;

/// OR Phaser, mono in and out
pub type Mono = Phaser<1>;
/// OR Phaser Stereo: one chain per channel, LFO spread between them
pub type Stereo = Phaser<2>;
