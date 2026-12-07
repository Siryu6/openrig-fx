//! OR Rotary: a rotary speaker in the manner of the two-rotor organ
//! cabinets (the 122 and its kin), mono in, stereo out.
//!
//! The input goes through the cabinet's tube amplifier first: a tanh
//! biased off centre, so it breaks up asymmetrically, run at twice the
//! sample rate with first-order antiderivative anti-aliasing. Its small
//! signal gain and its level at half scale stay at one whatever the
//! drive, so turning it up changes the grit and not the level.
//!
//! A fourth-order Linkwitz-Riley crossover at 800 Hz (the 122's) splits
//! the signal between the horn and the drum. Each rotor is a moving
//! source: its sound reaches a microphone through a delay line read at
//! the distance between the rotor's mouth and the microphone, so the
//! delay follows the geometry exactly and the Doppler shift comes out of
//! it, as in Smith, Serafin, Abel and Berners, "Doppler Simulation and
//! the Leslie" (DAFx 2002). The horn's mouth is 19.2 cm from its axis
//! and the drum's 22 cm; turning at 6.67 Hz, the horn's pitch swings by
//! about ±2.3 %. Its level and treble also depend on the way it points
//! (the beaming measured by Smith et al.): the gain falls to a fifth and
//! a one-pole low pass falls from 16 kHz to 2.5 kHz as it turns away.
//! The drum beams less and keeps its treble.
//!
//! The cabinet's walls send the horn back as mirror images (the back
//! wall and both sides) and the drum through the back wall: each image is
//! another moving source with its own delay and Doppler shift, mixed in
//! by Cabinet. Two horn microphones sit at the mic distance from the
//! axis, their spread apart; the drum is heard by one and goes to both
//! sides.
//!
//! The rotors are [`orx_dsp::modulation::Rotor`]s: their speed follows the
//! target with a first-order lag, faster speeding up than slowing down
//! for the horn, the other way round for the drum (Herrera, Hanson and
//! Abel, "Discrete Time Emulation of the Leslie Speaker", AES 2009, and
//! measurements of a 122XB). Chorale is 0.8 Hz for the horn and 0.67 Hz
//! for the drum (48 and 40 rpm), tremolo 6.67 Hz and 5.7 Hz (400 and
//! 342 rpm). The brake sets both targets to zero; a small fixed
//! deceleration near the target brings a braked rotor to rest.
//!
//! Every parameter is smoothed per sample and the output is identical
//! whatever the host's block size.

mod info;
mod rotary;

pub use info::ROTARY;
pub use rotary::Rotary;
