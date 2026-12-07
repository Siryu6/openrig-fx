//! OR Envelope Filter: the auto-wah of the funk pedals.
//!
//! An envelope follower listens to the playing and moves a resonant
//! filter with it: each picked note opens the filter and lets it close
//! as the note fades, the "quack" of the envelope filters of the 1970s.
//!
//! - The input, times the sensitivity, goes through a peak follower with
//!   the attack and release times of the controls (each the time to cover
//!   1 − 1/e of a step, `orx_dsp::env::EnvelopeFollower`), then a fixed
//!   3 ms lag that smooths the ripple of the rectified signal.
//! - The envelope `e` becomes a position `p = 1 − e^(−e)` along the sweep:
//!   linear for soft playing, settling toward the top for hard playing.
//!   Down turns it into `1 − p`.
//! - The filter's frequency is `low·(high/low)^p`, in equal octaves, on
//!   the same swept state variable filter as OR Wah
//!   (`orx_dsp::filter::swept::SweptSvf`), stable at any Q moved every
//!   sample.
//! - Low pass: the filter's low pass output times `1.4·Q^−¼`, a peak of
//!   `1.4·Q^¾` over a passband that drops a little as the resonance
//!   rises. Band pass: its band pass at `2·√Q` at the centre, as the
//!   wah's. Both sit within a few dB of the dry signal on played notes.
//! - Mix blends the dry input back in; the type and direction crossfade
//!   over 20 ms, every other control glides, and the output is identical
//!   whatever the host's block size.

mod envelope;
mod info;

pub use envelope::{BP_LEVEL, EnvelopeFilter, LP_LEVEL, LP_Q_POWER, RIPPLE_MS, position};
pub use info::ENVELOPE_FILTER;
