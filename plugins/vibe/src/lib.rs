//! OR Vibe: four first-order phase stages swept by a lamp shining on a
//! photocell, in the manner of the late 1960s vibe pedals.
//!
//! The stages are all-pass filters whose resistor is the photocell; their
//! capacitors are staggered (15 nF, 220 nF, 470 pF, 4.7 nF), so each one
//! turns its phase in a different part of the spectrum and the notches
//! they make with the dry signal are uneven, unlike a phaser's. A stage's
//! corner is `1 / (2π·R·C)`, with the cell's resistance going from 4 kΩ
//! under full light to 250 kΩ in the dark.
//!
//! The sweep comes from a sine oscillator driving the lamp, and the lamp
//! is what gives the vibe its throb (`orx_dsp::modulation::Lamp`): the
//! filament heats faster than it cools and its light grows as the square
//! of its heat, so it flashes at the top of each cycle and stays dim
//! between; the cell's conductance follows the light in about 6 ms and
//! lets go of it in about 60 ms. The sweep rises fast and falls slowly,
//! and narrows as the speed goes up, since the lamp and the cell no
//! longer keep up.
//!
//! Intensity sets the swing of the lamp's drive around half current.
//! Chorus mode mixes the shifted signal with the dry one, half and half;
//! vibrato mode plays it alone, a pure pitch wobble. A mode change glides
//! the mix over 10 ms; every parameter is smoothed per sample and the
//! output is identical whatever the host's block size. The stereo
//! version sweeps both channels' stages with the same lamp; the
//! oscillator follows the host tempo when a note value is chosen.

mod info;
mod vibe;

pub use info::{MONO, STEREO};
pub use vibe::Vibe;

/// OR Vibe, mono in and out
pub type Mono = Vibe<1>;
/// OR Vibe Stereo: both channels swept by one lamp
pub type Stereo = Vibe<2>;
