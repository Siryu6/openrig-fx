//! OR Spring: the spring reverb of guitar amps.
//!
//! The springs are modelled as dispersive delay loops (see [`tank`]): each
//! echo of the driver's pulse comes back as a chirp, smeared further at
//! every round trip, with the bright "drip" above the springs' transition
//! frequency. It is set the way amp reverb units and spring pedals are:
//! Dwell (how hard the driver pushes the springs), Decay in seconds,
//! Tension (slow, long chirps when loose; quick and bright when tight),
//! Drip, the number of springs, filters on the reverb and Mix.
//!
//! - The driver is a soft-clipping stage (anti-aliased `tanh`) after a
//!   120 Hz high pass: the springs carry little bass, and a hard dwell
//!   squashes into the gritty splash of a cranked tank.
//! - One spring is centred; two spread to the sides; the third sits in
//!   the middle. Each spring has its own travel time, dispersion and
//!   wander, as no two springs of a tank are alike. A spring out of the
//!   mix is not computed.
//! - Mix: dry at unity and reverb rising up to 50 %, dry falling above.
//! - Trails: bypassed, the input fades out and the reverb rings out over
//!   the dry signal; the plugin stops once the springs hold less than
//!   −100 dBFS for a whole round trip.
//!
//! Zero latency.

mod info;
mod spring;
mod tank;

pub use info::{MAX_DECAY_S, MIN_DECAY_S, SPRING};
pub use spring::Spring;
