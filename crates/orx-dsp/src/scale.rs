//! Keys and scales, for harmonies that stay in a key: which notes belong
//! to a scale, and the interval a number of scale steps makes from a note.
//!
//! Notes are MIDI note numbers (60 is middle C), keys pitch classes (0 is
//! C, 11 is B). A *step* is one note of the scale. Intervals are named as
//! in a seven-note scale, in steps: 2 is a third (major or minor, as the
//! key has it), 4 a fifth, 7 an octave. A pentatonic scale has fewer
//! steps to the octave, so its intervals are the nearest it has: a 2nd is
//! one step, a 3rd or a 4th two (a third or a fourth), a 5th three, a 6th
//! or a 7th four, an octave five.
//!
//! A note outside the scale is harmonised like the nearest scale note,
//! moved by the same number of semitones (on a tie, the scale note below):
//! a chromatic passing note gets a parallel harmony, and a bend through
//! an out-of-scale note keeps its interval until it reaches the next
//! scale note.

/// A scale: the notes of a key, as semitones above its tonic
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scale {
    /// Ionian: 0 2 4 5 7 9 11
    Major,
    /// Aeolian: 0 2 3 5 7 8 10
    NaturalMinor,
    /// 0 2 3 5 7 9 10
    Dorian,
    /// 0 1 3 5 7 8 10
    Phrygian,
    /// 0 2 4 6 7 9 11
    Lydian,
    /// 0 2 4 5 7 9 10
    Mixolydian,
    /// 0 2 3 5 7 8 11: the minor with a raised seventh
    HarmonicMinor,
    /// 0 2 3 5 7 9 11: the jazz (ascending) melodic minor
    MelodicMinor,
    /// 0 2 4 7 9
    MajorPentatonic,
    /// 0 3 5 7 10
    MinorPentatonic,
}

impl Scale {
    pub const ALL: [Scale; 10] = [
        Scale::Major,
        Scale::NaturalMinor,
        Scale::Dorian,
        Scale::Phrygian,
        Scale::Lydian,
        Scale::Mixolydian,
        Scale::HarmonicMinor,
        Scale::MelodicMinor,
        Scale::MajorPentatonic,
        Scale::MinorPentatonic,
    ];

    /// The scale's notes, semitones above the tonic, rising from 0
    pub const fn degrees(self) -> &'static [i32] {
        match self {
            Scale::Major => &[0, 2, 4, 5, 7, 9, 11],
            Scale::NaturalMinor => &[0, 2, 3, 5, 7, 8, 10],
            Scale::Dorian => &[0, 2, 3, 5, 7, 9, 10],
            Scale::Phrygian => &[0, 1, 3, 5, 7, 8, 10],
            Scale::Lydian => &[0, 2, 4, 6, 7, 9, 11],
            Scale::Mixolydian => &[0, 2, 4, 5, 7, 9, 10],
            Scale::HarmonicMinor => &[0, 2, 3, 5, 7, 8, 11],
            Scale::MelodicMinor => &[0, 2, 3, 5, 7, 9, 11],
            Scale::MajorPentatonic => &[0, 2, 4, 7, 9],
            Scale::MinorPentatonic => &[0, 3, 5, 7, 10],
        }
    }

    /// Whether `note` belongs to the scale in `key`
    pub fn contains(self, key: i32, note: i32) -> bool {
        self.degrees().contains(&(note - key).rem_euclid(12))
    }

    /// The scale note `note` is harmonised as, counted in scale steps from
    /// the tonic of octave 0 of `key` (step 7 of a seven-note scale is the
    /// tonic an octave up): `note` itself when in the scale, else the
    /// nearest scale note, the one below on a tie
    pub fn step_of(self, key: i32, note: i32) -> i32 {
        let degrees = self.degrees();
        let n = degrees.len() as i32;
        let rel = note - key;
        let (octave, pc) = (rel.div_euclid(12), rel.rem_euclid(12));
        // Scale notes around `pc`, the tonic an octave up included
        let mut best = (0, i32::MAX);
        for i in 0..=n {
            let semis = if i == n { 12 } else { degrees[i as usize] };
            let distance = (pc - semis).abs();
            if distance < best.1 {
                best = (i, distance);
            }
        }
        octave * n + best.0
    }

    /// Semitones above the tonic of octave 0 of the scale note `step`
    /// steps up (negative: below)
    pub fn semitones_at(self, step: i32) -> i32 {
        let degrees = self.degrees();
        let n = degrees.len() as i32;
        12 * step.div_euclid(n) + degrees[step.rem_euclid(n) as usize]
    }

    /// Scale steps of the interval named `interval` steps of a seven-note
    /// scale (negative: below): the same in a seven-note scale; in a
    /// pentatonic one, the steps of the five nearest to it (octaves are
    /// always octaves)
    pub fn steps(self, interval: i32) -> i32 {
        const PENTATONIC: [i32; 7] = [0, 1, 2, 2, 3, 4, 4];
        let n = self.degrees().len() as i32;
        if n == 7 {
            return interval;
        }
        let k = interval.abs();
        interval.signum() * (k / 7 * n + PENTATONIC[(k % 7) as usize])
    }

    /// The harmony of `note` at the interval named `interval` (see
    /// [`Scale::steps`]) in `key`, as a shift in semitones: from the scale
    /// note `note` is harmonised as (see [`Scale::step_of`]) to the scale
    /// note that many steps away
    pub fn harmony(self, key: i32, note: i32, interval: i32) -> i32 {
        let from = self.step_of(key, note);
        self.semitones_at(from + self.steps(interval)) - self.semitones_at(from)
    }
}

/// Semitones of a fixed interval of `steps` steps of the major scale from
/// its tonic, whatever the note (a third is 4, a fifth 7, an octave 12;
/// below, the same downwards): a harmony that does not follow a key
pub fn fixed_interval(steps: i32) -> i32 {
    steps.signum() * Scale::Major.semitones_at(steps.abs())
}

#[cfg(test)]
mod tests {
    use super::*;

    const C: i32 = 0;
    const E: i32 = 4;
    const G: i32 = 7;
    const A: i32 = 9;

    #[test]
    fn thirds_in_c_major_are_major_on_c_f_g_and_minor_elsewhere() {
        // C4 D4 E4 F4 G4 A4 B4
        let shifts: Vec<i32> = [60, 62, 64, 65, 67, 69, 71].iter().map(|n| Scale::Major.harmony(C, *n, 2)).collect();
        assert_eq!(shifts, [4, 3, 3, 4, 4, 3, 3]);
    }

    #[test]
    fn steps_wrap_across_octaves_both_ways() {
        // A fifth above B in C major is the diminished F (6), a sixth below
        // C is E (−8), an octave is 12 from any note
        assert_eq!(Scale::Major.harmony(C, 71, 4), 6);
        assert_eq!(Scale::Major.harmony(C, 60, -5), -8);
        for scale in Scale::ALL {
            for note in 40..90 {
                if scale.contains(A, note) {
                    assert_eq!(scale.harmony(A, note, 7), 12, "{scale:?} {note}");
                    assert_eq!(scale.harmony(A, note, -7), -12, "{scale:?} {note}");
                    assert_eq!(scale.harmony(A, note, 0), 0);
                }
            }
        }
    }

    #[test]
    fn the_harmony_lands_in_the_scale() {
        for scale in Scale::ALL {
            for key in 0..12 {
                for note in 36..96 {
                    for steps in -7..=7 {
                        let h = note + scale.harmony(key, note, steps);
                        if scale.contains(key, note) {
                            assert!(scale.contains(key, h), "{scale:?} key {key} note {note} steps {steps}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn harmonic_minor_has_its_augmented_second() {
        // E harmonic minor: a third above C is D# (4, major), above D# it
        // is F# (3), and a second above C is D# (3)
        assert_eq!(Scale::HarmonicMinor.harmony(E, 60, 2), 4);
        assert_eq!(Scale::HarmonicMinor.harmony(E, 63, 2), 3);
        assert_eq!(Scale::HarmonicMinor.harmony(E, 60, 1), 3);
    }

    #[test]
    fn out_of_scale_notes_follow_the_nearest_scale_note() {
        // C# in C major: halfway between C and D, so like C (a major
        // third, parallel); Eb in G major: one from D, one from E, so
        // like D
        assert_eq!(Scale::Major.step_of(C, 61), Scale::Major.step_of(C, 60));
        assert_eq!(Scale::Major.harmony(C, 61, 2), 4);
        assert_eq!(Scale::Major.harmony(G, 63, 2), Scale::Major.harmony(G, 62, 2));
        // B in A minor pentatonic (A C D E G) is nearer C than A
        assert_eq!(Scale::MinorPentatonic.step_of(A, 59), Scale::MinorPentatonic.step_of(A, 60));
        // F# in A minor pentatonic is nearer G (one) than E (two); G#,
        // one from G and one from the A above, goes with G
        assert_eq!(Scale::MinorPentatonic.harmony(A, 66, 1), Scale::MinorPentatonic.harmony(A, 67, 1));
        assert_eq!(Scale::MinorPentatonic.step_of(A, 68), Scale::MinorPentatonic.step_of(A, 67));
    }

    #[test]
    fn pentatonic_intervals_are_the_nearest_of_the_five() {
        // C major pentatonic, a 3rd up is two steps: C→E, D→G, E→A, G→C,
        // A→D; a 5th three: C→G, D→A, E→C, G→D, A→E
        let thirds: Vec<i32> = [60, 62, 64, 67, 69].iter().map(|n| Scale::MajorPentatonic.harmony(C, *n, 2)).collect();
        assert_eq!(thirds, [4, 5, 5, 5, 5]);
        let fifths: Vec<i32> = [60, 62, 64, 67, 69].iter().map(|n| Scale::MajorPentatonic.harmony(C, *n, 4)).collect();
        assert_eq!(fifths, [7, 7, 8, 7, 7]);
        let steps: Vec<i32> = (-8..=8).map(|i| Scale::MinorPentatonic.steps(i)).collect();
        assert_eq!(steps, [-6, -5, -4, -4, -3, -2, -2, -1, 0, 1, 2, 2, 3, 4, 4, 5, 6]);
        assert_eq!(Scale::Dorian.steps(-9), -9);
    }

    #[test]
    fn fixed_intervals_ignore_the_key() {
        let all: Vec<i32> = (-7..=7).map(fixed_interval).collect();
        assert_eq!(all, [-12, -11, -9, -7, -5, -4, -2, 0, 2, 4, 5, 7, 9, 11, 12]);
    }
}
