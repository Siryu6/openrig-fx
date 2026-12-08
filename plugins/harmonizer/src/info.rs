//! Description of OR Harmonizer. Port indices and symbols are frozen (see
//! `ports.lock`).

use orx_dsp::Smoothing;
use orx_dsp::scale::Scale;
use orx_plugin::view::{View, ViewKind};
use orx_plugin::{Choice, Class, Face, Meter, Param, PluginInfo, Port, Preset, Role, Unit, Version};

/// Latency of the voices against splice quality, in choice order (as OR
/// Drop's)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Voices 6 ms behind the guitar
    Tight = 0,
    /// 14 ms: cleaner harmonies below the note on the low strings
    Quality = 1,
}

impl Mode {
    pub const ALL: [Mode; 2] = [Mode::Tight, Mode::Quality];

    pub(crate) fn from_value(v: i32) -> Self {
        if v == 1 { Mode::Quality } else { Mode::Tight }
    }
}

/// How the voices' intervals are found: in a scale of the key, or fixed
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Harmony {
    /// The interval of the scale steps from the note played, in the key
    Diatonic(Scale),
    /// The major-scale interval of the steps, whatever the note (no
    /// tracking needed)
    Fixed,
}

impl Harmony {
    /// In the order of the Scale control's choices
    pub const ALL: [Harmony; 11] = [
        Harmony::Diatonic(Scale::Major),
        Harmony::Diatonic(Scale::NaturalMinor),
        Harmony::Diatonic(Scale::Dorian),
        Harmony::Diatonic(Scale::Phrygian),
        Harmony::Diatonic(Scale::Lydian),
        Harmony::Diatonic(Scale::Mixolydian),
        Harmony::Diatonic(Scale::HarmonicMinor),
        Harmony::Diatonic(Scale::MelodicMinor),
        Harmony::Diatonic(Scale::MajorPentatonic),
        Harmony::Diatonic(Scale::MinorPentatonic),
        Harmony::Fixed,
    ];

    pub(crate) fn from_value(v: i32) -> Self {
        Self::ALL[(v.max(0) as usize).min(Self::ALL.len() - 1)]
    }

    /// Semitones from `note` to its harmony `steps` steps away in `key`
    pub fn shift(self, key: i32, note: i32, steps: i32) -> i32 {
        match self {
            Harmony::Diatonic(scale) => scale.harmony(key, note, steps),
            Harmony::Fixed => orx_dsp::scale::fixed_interval(steps),
        }
    }
}

const KEYS: &[Choice] = &[
    Choice::new(0.0, "C"),
    Choice::new(1.0, "C#"),
    Choice::new(2.0, "D"),
    Choice::new(3.0, "Eb"),
    Choice::new(4.0, "E"),
    Choice::new(5.0, "F"),
    Choice::new(6.0, "F#"),
    Choice::new(7.0, "G"),
    Choice::new(8.0, "Ab"),
    Choice::new(9.0, "A"),
    Choice::new(10.0, "Bb"),
    Choice::new(11.0, "B"),
];

const SCALES: &[Choice] = &[
    Choice::new(0.0, "Major"),
    Choice::new(1.0, "Minor"),
    Choice::new(2.0, "Dorian"),
    Choice::new(3.0, "Phrygian"),
    Choice::new(4.0, "Lydian"),
    Choice::new(5.0, "Mixolydian"),
    Choice::new(6.0, "Harmonic Minor"),
    Choice::new(7.0, "Melodic Minor"),
    Choice::new(8.0, "Major Pentatonic"),
    Choice::new(9.0, "Minor Pentatonic"),
    Choice::new(10.0, "Fixed"),
];

/// Scale steps of the intervals, octave below to octave above
const INTERVALS: &[Choice] = &[
    Choice::new(-7.0, "Octave below"),
    Choice::new(-6.0, "7th below"),
    Choice::new(-5.0, "6th below"),
    Choice::new(-4.0, "5th below"),
    Choice::new(-3.0, "4th below"),
    Choice::new(-2.0, "3rd below"),
    Choice::new(-1.0, "2nd below"),
    Choice::new(0.0, "Unison"),
    Choice::new(1.0, "2nd above"),
    Choice::new(2.0, "3rd above"),
    Choice::new(3.0, "4th above"),
    Choice::new(4.0, "5th above"),
    Choice::new(5.0, "6th above"),
    Choice::new(6.0, "7th above"),
    Choice::new(7.0, "Octave above"),
];

const VOICES: &[Choice] = &[Choice::new(1.0, "One"), Choice::new(2.0, "Two")];
const MODES: &[Choice] = &[Choice::new(0.0, "Tight"), Choice::new(1.0, "Quality")];

/// Widest detune of a voice, cents
pub const DETUNE: f32 = 50.0;
/// Longest delay of a voice, ms
pub const DELAY_MAX_MS: f32 = 50.0;
/// Glide range, ms
pub const GLIDE_MIN_MS: f32 = 1.0;
pub const GLIDE_MAX_MS: f32 = 200.0;

const LEVEL: Smoothing = Smoothing::Linear { ms: 30.0 };

const KEY: Port = Port::param("key", "Key", Param::choice(0.0, KEYS).primary(1))
    .comment("Key of the song: the tonic of the scale the harmonies stay in.");
const SCALE: Port = Port::param("scale", "Scale", Param::choice(0.0, SCALES).primary(2)).comment(
    "Scale of the key. The voices' intervals are counted in its notes: a 3rd above is major or minor as the key has it. In the pentatonic scales an interval is the nearest of the five notes: a 3rd is a third or a fourth, a 6th a sixth or a seventh. Fixed ignores the key: a 3rd is always 4 semitones, a 5th 7, and the voices need no tracking (for chords too).",
);
const VOICE_COUNT: Port = Port::param("voices", "Voices", Param::choice(1.0, VOICES).primary(3))
    .comment("One harmony voice, or two (voice 2 fades in and out).");

const fn interval(symbol: &'static str, name: &'static str, default: f32, rank: u8) -> Port {
    Port::param(symbol, name, Param::choice(default, INTERVALS).primary(rank)).comment(
        "Interval of the voice in scale steps from the note played: a 3rd above is two notes up the scale. A note outside the scale is harmonised like the nearest scale note (the one below on a tie), moved by as many semitones.",
    )
}

const fn level(symbol: &'static str, name: &'static str, default: f32, rank: u8) -> Port {
    Port::param(symbol, name, Param::float(default, 0.0, 100.0).unit(Unit::Percent).smooth(LEVEL).primary(rank))
        .comment("Level of the voice, 100 % as loud as the guitar.")
}

const fn pan(symbol: &'static str, name: &'static str, default: f32) -> Port {
    Port::param(symbol, name, Param::float(default, -100.0, 100.0).unit(Unit::Percent).smooth(LEVEL))
        .comment("Place of the voice between the left (−100 %) and the right (100 %) output, at equal power.")
}

const fn detune(symbol: &'static str, name: &'static str) -> Port {
    Port::param(
        symbol,
        name,
        Param::float(0.0, -DETUNE, DETUNE).unit(Unit::Cents).smooth(Smoothing::Linear { ms: 30.0 }),
    )
    .comment("Fine offset of the voice, cents: a few cents thicken it like a second player.")
}

const fn delay(symbol: &'static str, name: &'static str) -> Port {
    Port::param(symbol, name, Param::float(0.0, 0.0, DELAY_MAX_MS).unit(Unit::Ms)).comment(
        "Extra delay of the voice, ms, crossfaded when changed: 10 to 30 ms sounds like another guitarist, and widens it.",
    )
}

const V1_INTERVAL: Port = interval("v1_interval", "Voice 1", 2.0, 4);
const V1_LEVEL: Port = level("v1_level", "Voice 1 level", 80.0, 5);
const V1_PAN: Port = pan("v1_pan", "Voice 1 pan", -30.0);
const V1_DETUNE: Port = detune("v1_detune", "Voice 1 detune");
const V1_DELAY: Port = delay("v1_delay", "Voice 1 delay");
const V2_INTERVAL: Port = interval("v2_interval", "Voice 2", 4.0, 6);
const V2_LEVEL: Port = level("v2_level", "Voice 2 level", 80.0, 7);
const V2_PAN: Port = pan("v2_pan", "Voice 2 pan", 30.0);
const V2_DETUNE: Port = detune("v2_detune", "Voice 2 detune");
const V2_DELAY: Port = delay("v2_delay", "Voice 2 delay");
const DRY: Port =
    Port::param("dry", "Dry", Param::float(100.0, 0.0, 100.0).unit(Unit::Percent).smooth(LEVEL).primary(8))
        .comment("Level of the guitar itself, in the centre, never delayed.");
const GLIDE: Port = Port::param(
    "glide",
    "Glide",
    Param::float(6.0, GLIDE_MIN_MS, GLIDE_MAX_MS).unit(Unit::Ms).log().primary(9),
)
.comment("How a voice moves to its next interval when the note changes: two lags of this time in series. Short follows fast lines, long slides like a pedal steel.");
const MODE: Port = Port::param("mode", "Mode", Param::choice(0.0, MODES).primary(10)).comment(
    "Tight: the voices 6 ms behind the guitar. Quality: 14 ms, smoother harmonies below the note on the low strings. The guitar itself is never delayed.",
);
const NOTE: Port = Port::meter("note", "Note", Meter::new(0.0, 127.0).unit(Unit::Midi).role(Role::DetectedNote))
    .comment("Note the voices harmonise, MIDI note number; 0 when none.");
const CENTS: Port = Port::meter("cents", "Cents", Meter::new(-50.0, 50.0).unit(Unit::Cents).role(Role::DetectedCents))
    .comment("How far the guitar is from that note now, cents.");
const TRACKING: Port = Port::meter("tracking", "Tracking", Meter::new(0.0, 1.0).role(Role::TrackingQuality))
    .comment("How periodic the input is, 0 to 1: a single note near 1, a chord or noise lower. Under 0.5 there is no note to harmonise.");
const V1_SHIFT: Port =
    Port::meter("v1_shift", "Voice 1 shift", Meter::new(-12.0, 12.0).unit(Unit::Semitones).role(Role::PitchShift))
        .comment("Pitch shift of voice 1 now, semitones, after the glide.");
const V2_SHIFT: Port = Port::meter("v2_shift", "Voice 2 shift", Meter::new(-12.0, 12.0).unit(Unit::Semitones))
    .comment("Pitch shift of voice 2 now, semitones, after the glide.");

const E: f32 = 4.0;
const G: f32 = 7.0;
const A: f32 = 9.0;
const D: f32 = 2.0;

const PRESETS: &[Preset] = &[
    Preset { name: "Thirds in G", id: "thirds-in-g", values: &[("key", G), ("v1_level", 90.0), ("v1_pan", 0.0)] },
    Preset {
        name: "Maiden Twin Leads",
        id: "maiden-twin-leads",
        values: &[
            ("key", E),
            ("scale", 6.0),
            ("v1_level", 100.0),
            ("v1_pan", 70.0),
            ("v1_detune", 4.0),
            ("v1_delay", 14.0),
        ],
    },
    Preset {
        name: "Fifths",
        id: "fifths",
        values: &[("key", A), ("scale", 1.0), ("v1_interval", 4.0), ("v1_level", 70.0), ("v1_pan", 0.0)],
    },
    Preset {
        name: "Octave + Fifth",
        id: "octave-fifth",
        values: &[
            ("scale", 10.0),
            ("voices", 2.0),
            ("v1_interval", 7.0),
            ("v1_level", 60.0),
            ("v2_interval", 4.0),
            ("v2_level", 50.0),
        ],
    },
    Preset {
        name: "Sixths Below",
        id: "sixths-below",
        values: &[("key", D), ("v1_interval", -5.0), ("v1_level", 85.0), ("v1_pan", 25.0), ("mode", 1.0)],
    },
    Preset {
        name: "Thirds and Fifths",
        id: "thirds-and-fifths",
        values: &[
            ("key", A),
            ("scale", 2.0),
            ("voices", 2.0),
            ("v1_pan", -60.0),
            ("v1_delay", 9.0),
            ("v2_pan", 60.0),
            ("v2_delay", 17.0),
        ],
    },
];

/// OR Harmonizer
pub static HARMONIZER: PluginInfo = PluginInfo {
    uri: "https://openrig.eu/plugins/harmonizer",
    name: "OR Harmonizer",
    description: "Intelligent harmonies that stay in the key: one or two voices a 3rd, 5th, 6th or any scale interval above or below each note you play, major or minor as the key and scale have it (major, minor, the modes, harmonic and melodic minor, pentatonics), or fixed intervals. Each voice has its level, pan, detune and delay for twin-guitar width. Built on OR Drop's time-domain shifter: for single-note lines; chords pass but the voices drift. Mono in, stereo out; the guitar itself is never delayed.",
    class: Class::Pitch,
    version: Version::parse("0.2.0"),
    license: "GPL-3.0-or-later",
    ports: &[
        Port::audio_in("in", "In"),
        Port::audio_out("out_l", "Out L"),
        Port::audio_out("out_r", "Out R"),
        KEY,
        SCALE,
        VOICE_COUNT,
        V1_INTERVAL,
        V1_LEVEL,
        V1_PAN,
        V1_DETUNE,
        V1_DELAY,
        V2_INTERVAL,
        V2_LEVEL,
        V2_PAN,
        V2_DETUNE,
        V2_DELAY,
        DRY,
        GLIDE,
        MODE,
        Port::enabled(),
        NOTE,
        CENTS,
        TRACKING,
        V1_SHIFT,
        V2_SHIFT,
    ],
    presets: PRESETS,
    view: Some(View::new(ViewKind::Pitch)),
    face: Face::basic(
        "Diatonic harmonies in your key",
        &[
            "key",
            "scale",
            "voices",
            "v1_interval",
            "v1_level",
            "v2_interval",
            "v2_level",
            "dry",
            "glide",
            "mode",
            "v1_pan",
            "v1_detune",
            "v1_delay",
            "v2_pan",
            "v2_detune",
            "v2_delay",
        ],
    ),
    hard_rt: true,
};
