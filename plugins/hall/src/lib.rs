//! OR Hall: a room, hall and cathedral reverb for guitar.
//!
//! The classic structure of algorithmic hall reverbs: early reflections
//! first, then a late reverb that turns dense and smooth.
//!
//! - Mode picks the space (see [`space`]): a room, a concert hall or a
//!   cathedral, each with its own early reflections, input diffusion,
//!   line lengths and modulation depth. A change fades the reverb out
//!   (25 ms), empties it and fades the new space in: the tail of the old
//!   space is cut, as on hardware reverbs.
//! - Pre-delay: a line per input, read with a cubic interpolator; a
//!   change crossfades to the new time. The early reflections are taps
//!   on the same lines past the pre-delay, scaled by the size; the late
//!   reverb is fed from a tap where the reflections thin out.
//! - The late reverb is an eight-line feedback delay network (see
//!   [`tank`]) with the decay in seconds for three bands, which is also
//!   what a host draws as the decay curve view.
//! - Size scales the reflections and the lines (50 to 150 %), gliding
//!   over a second; the decay time stays as set.
//! - Freeze: the input fades out and every loop gain fades to unity
//!   (60 ms), so the reverb holds; released, the decay takes over again.
//! - The filters on the reverb are state variable filters (12 dB/oct),
//!   crossfaded in and out so their "off" ends are exactly transparent.
//! - Mix: dry at unity and reverb rising up to 50 %, dry falling above.
//! - Trails: bypassed, the input fades out and the reverb rings out over
//!   the dry signal; the plugin stops once the hall holds less than
//!   −100 dBFS for a whole turn (a frozen tail is cut after 30 s).
//!
//! Cost: about 30 delay-line reads a sample, no oversampling (the loop
//! has no non-linearity). Zero latency.

mod hall;
mod info;
mod space;
mod tank;

pub use hall::Hall;
pub use info::{HALL, MAX_DECAY_S, MAX_PREDELAY_MS, MAX_SIZE, MIN_DECAY_S, MIN_SIZE};
