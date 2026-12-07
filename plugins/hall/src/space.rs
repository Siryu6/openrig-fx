//! The three spaces: their early reflections, input diffusion and the
//! lengths of the late reverb's lines, at size 100 %.
//!
//! The early reflections are the first echoes off the walls, sparse and
//! distinct, which tell the ear the size and shape of a space before the
//! reverb turns into a dense tail. Each space has eight per side: most off
//! the near walls on the same side, a few crossing over from the far
//! side, falling in level as they travel further. The right side's are
//! the left's moved a little later, so the two sides do not line up.
//! The late reverb starts as the reflections thin out.

/// Taps of the early reflections per side
pub(crate) const TAPS: usize = 8;
/// Input all-passes per side
pub(crate) const DIFFUSERS: usize = 4;
/// Lines of the late reverb
pub(crate) const LINES: usize = 8;

/// One space
pub(crate) struct Space {
    /// Early reflections: time (ms), gain, from the opposite side
    pub(crate) taps: [(f64, f32, bool); TAPS],
    /// The right side's taps are this much later
    pub(crate) right_stretch: f64,
    /// The late reverb starts this long after the pre-delay, ms
    pub(crate) late_ms: f64,
    /// Input all-passes, ms (the right side's are 13 % longer)
    pub(crate) diffusers: [f64; DIFFUSERS],
    /// Gain of the input all-passes
    pub(crate) diffusion: f32,
    /// Lines of the late reverb, ms
    pub(crate) lines: [f64; LINES],
    /// Largest excursion of the line modulation at 100 %, ms
    pub(crate) excursion_ms: f64,
    /// Output level: a bigger space builds slower, so its reverb comes
    /// up to the same loudness on a played note
    pub(crate) level: f32,
}

/// Line lengths relative to a space's mean: spread over about an octave,
/// none a simple ratio of another, so their echoes never pile up
const SPREAD: [f64; LINES] = [0.617, 0.703, 0.781, 0.869, 0.953, 1.061, 1.171, 1.297];

const fn lines(mean_ms: f64) -> [f64; LINES] {
    let mut l = [0.0; LINES];
    let mut i = 0;
    while i < LINES {
        l[i] = SPREAD[i] * mean_ms;
        i += 1;
    }
    l
}

pub(crate) const ROOM: Space = Space {
    taps: [
        (3.1, 0.80, false),
        (5.3, 0.62, true),
        (7.9, 0.62, false),
        (10.2, 0.50, false),
        (13.7, 0.40, true),
        (16.4, 0.38, false),
        (19.9, 0.30, false),
        (24.3, 0.22, true),
    ],
    right_stretch: 1.083,
    late_ms: 10.0,
    diffusers: [1.1, 1.7, 2.9, 4.3],
    diffusion: 0.70,
    lines: lines(24.0),
    excursion_ms: 0.35,
    level: 0.9,
};

pub(crate) const HALL: Space = Space {
    taps: [
        (7.3, 0.70, false),
        (12.5, 0.58, true),
        (18.9, 0.55, false),
        (24.1, 0.45, false),
        (31.7, 0.38, true),
        (38.3, 0.33, false),
        (46.2, 0.27, false),
        (55.9, 0.20, true),
    ],
    right_stretch: 1.071,
    late_ms: 22.0,
    diffusers: [1.5, 2.3, 4.1, 6.2],
    diffusion: 0.65,
    lines: lines(52.0),
    excursion_ms: 0.6,
    level: 1.15,
};

pub(crate) const CATHEDRAL: Space = Space {
    taps: [
        (13.0, 0.60, false),
        (23.0, 0.52, true),
        (34.0, 0.50, false),
        (46.0, 0.42, false),
        (59.0, 0.36, true),
        (73.0, 0.31, false),
        (88.0, 0.26, false),
        (104.0, 0.20, true),
    ],
    right_stretch: 1.059,
    late_ms: 40.0,
    diffusers: [2.1, 3.3, 5.7, 8.9],
    diffusion: 0.62,
    lines: lines(88.0),
    excursion_ms: 0.9,
    level: 1.45,
};

pub(crate) const SPACES: [Space; 3] = [ROOM, HALL, CATHEDRAL];

/// Longest early reflection of any space at size 100 %, ms
pub(crate) fn longest_tap_ms() -> f64 {
    SPACES.iter().flat_map(|s| s.taps.iter().map(move |t| t.0 * s.right_stretch)).fold(0.0, f64::max)
}

/// Longest late line of any space at size 100 %, ms
pub(crate) fn longest_line_ms() -> f64 {
    SPACES.iter().flat_map(|s| s.lines).fold(0.0, f64::max)
}

/// Largest excursion of any space, ms
pub(crate) fn largest_excursion_ms() -> f64 {
    SPACES.iter().map(|s| s.excursion_ms).fold(0.0, f64::max)
}
