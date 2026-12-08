//! OR Freeze: a freeze and sustainer on a footswitch.
//!
//! - **Freeze** (a footswitch) holds the note or chord played just before
//!   the press, for as long as wanted. **Momentary**: frozen while the
//!   switch is on. **Latch**: each press freezes, holding the switch half a
//!   second lets everything go.
//! - **Layers**: a new freeze adds onto the sound held, and the layers
//!   already held lose **Layer Decay** each time, so stacking settles
//!   instead of building up (or, Layer off, it replaces them).
//! - **Attack** and **Release** fade the frozen sound in and out;
//!   **Texture** goes from the note held exactly to a shimmering wash;
//!   **Tone** darkens or thins it; **Level** and **Dry** set the mix.
//!
//! The freeze is spectral: the spectrum captured at the press is
//! resynthesised frame after frame with each bin's phase moving on at the
//! frequency of its partial, so there is no loop and no seam (see `engine` and
//! `docs/DESIGN.md`). The live signal is never delayed: no latency, and
//! with nothing held and Dry at 100 % the output is the input bit for bit.

pub mod engine;
mod freeze;
mod info;

pub use freeze::Freeze;
pub use info::{FREEZE_INFO, HOLD_TO_RELEASE_S, MAX_LAYERS, Mode, SPECTRUM_BINS};
