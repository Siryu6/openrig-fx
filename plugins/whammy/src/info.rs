//! Description of OR Whammy. Port indices and symbols are frozen (see
//! `ports.lock`).

use orx_dsp::Smoothing;
use orx_plugin::view::{View, ViewKind};
use orx_plugin::{Choice, Class, Face, Meter, Param, PluginInfo, Port, Preset, Role, Unit, Version};

/// Latency against splice quality, in choice order (as OR Drop's)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// 6 ms (12 ms past an octave up)
    Tight = 0,
    /// 14 ms (28 ms past an octave up): cleaner octaves down
    Quality = 1,
}

impl Mode {
    pub const ALL: [Mode; 2] = [Mode::Tight, Mode::Quality];

    pub(crate) fn from_value(v: i32) -> Self {
        if v == 1 { Mode::Quality } else { Mode::Tight }
    }
}

const MODES: &[Choice] = &[Choice::new(0.0, "Tight"), Choice::new(1.0, "Quality")];

/// Widest interval at the heel or the toe, semitones
pub const INTERVAL: i32 = 24;
/// Widest detune at the toe, cents
pub const DETUNE: f32 = 50.0;
/// Glide range, ms
pub const GLIDE_MIN_MS: f32 = 5.0;
pub const GLIDE_MAX_MS: f32 = 1000.0;

const PEDAL: Port = Port::param(
    "pedal",
    "Pedal",
    Param::float(0.0, 0.0, 100.0).unit(Unit::Percent).role(Role::PedalPosition).primary(1),
)
.comment(
    "Pedal position, 0 % heel down to 100 % toe down: the control an expression pedal drives. The pitch bends from the heel interval to the toe interval in equal semitones along the travel, through the glide.",
);
const TOE: Port = Port::param(
    "toe",
    "Toe",
    Param::int(12, -INTERVAL, INTERVAL).unit(Unit::Semitones).role(Role::PitchShift).primary(2),
)
.comment("Interval with the pedal toe down, semitones: +12 an octave up, +24 two (two shifters in series, twice the latency), +7 a fifth, −12 an octave down, −24 for a dive bomb.");
const HEEL: Port = Port::param(
    "heel",
    "Heel",
    Param::int(0, -INTERVAL, INTERVAL).unit(Unit::Semitones).primary(3),
)
.comment("Interval with the pedal heel down, semitones: 0 for a bend from the note itself, or a harmony interval to sweep from (+3 to a toe at +4: minor to major third).");
const DETUNE_PORT: Port = Port::param(
    "detune",
    "Detune",
    Param::float(0.0, -DETUNE, DETUNE).unit(Unit::Cents).smooth(Smoothing::Linear { ms: 30.0 }).primary(5),
)
.comment("Fine offset added at the toe, cents. With heel and toe at 0 and the mix at 50 %, the pedal sweeps from unison into a chorus-like doubling.");
const GLIDE: Port = Port::param(
    "glide",
    "Glide",
    Param::float(40.0, GLIDE_MIN_MS, GLIDE_MAX_MS).unit(Unit::Ms).log().primary(6),
)
.comment("How the pitch follows the pedal: two lags of this time constant in series, so a step of the pedal (a footswitch, a MIDI jump) becomes a smooth S-curve bend. Short for a tight whammy, long for slow dives.");
const MIX: Port = Port::param(
    "mix",
    "Mix",
    Param::float(100.0, 0.0, 100.0).unit(Unit::Percent).smooth(Smoothing::Linear { ms: 30.0 }).role(Role::Mix).primary(4),
)
.comment("100 %: the bent pitch alone, the whammy sound. Lower blends the guitar back in, delayed alike to stay in phase: 50 % for harmonies and detune.");
const MODE: Port = Port::param("mode", "Mode", Param::choice(0.0, MODES).primary(7)).comment(
    "Tight: 6 ms of latency. Quality: 14 ms, cleaner octaves down on the low strings. Past an octave up the two shifters in series double it. Reported to the host.",
);
const BEND: Port =
    Port::meter("bend", "Bend", Meter::new(-24.0, 24.0)).comment("Pitch shift now, semitones, after the glide.");
const NOTE: Port = Port::meter("note", "Note", Meter::new(0.0, 127.0).role(Role::DetectedNote))
    .comment("Note of the guitar the shifter follows, MIDI note number; 0 when there is no clear pitch.");
const TRACKING: Port = Port::meter("tracking", "Tracking", Meter::new(0.0, 1.0).role(Role::TrackingQuality))
    .comment("How periodic the input is, 0 to 1: a single note near 1, a chord or noise lower.");

const PRESETS: &[Preset] = &[
    Preset { name: "Octave Up", id: "octave-up", values: &[("toe", 12.0)] },
    Preset { name: "Two Octaves Up", id: "two-octaves-up", values: &[("toe", 24.0)] },
    Preset { name: "Fifth Up", id: "fifth-up", values: &[("toe", 7.0)] },
    Preset { name: "Octave Down", id: "octave-down", values: &[("toe", -12.0), ("mode", 1.0)] },
    Preset { name: "Dive Bomb", id: "dive-bomb", values: &[("toe", -24.0), ("glide", 150.0), ("mode", 1.0)] },
    Preset { name: "Shallow Detune", id: "shallow-detune", values: &[("toe", 0.0), ("detune", 8.0), ("mix", 50.0)] },
    Preset { name: "Deep Detune", id: "deep-detune", values: &[("toe", 0.0), ("detune", 25.0), ("mix", 50.0)] },
    Preset { name: "Harmony Third", id: "harmony-third", values: &[("heel", 3.0), ("toe", 4.0), ("mix", 50.0)] },
    Preset { name: "Octaves Down Up", id: "octaves-down-up", values: &[("heel", -12.0), ("toe", 12.0), ("mix", 50.0)] },
];

/// OR Whammy
pub static WHAMMY: PluginInfo = PluginInfo {
    uri: "https://openrig.eu/plugins/whammy",
    name: "OR Whammy",
    description: "Pitch bends on an expression pedal, in the manner of the classic whammy pedals: the pitch moves from the heel interval to the toe interval as the pedal travels, through a smooth glide. Octaves and two octaves up, fifths, octaves down, dive bombs, harmonies and detune, from OR Drop's time-domain shifter. Tight and Quality latencies, reported to the host. Map the Pedal control to an expression pedal.",
    class: Class::Pitch,
    version: Version::parse("0.2.0"),
    license: "GPL-3.0-or-later",
    ports: &[
        Port::audio_in("in", "In"),
        Port::audio_out("out", "Out"),
        PEDAL,
        TOE,
        HEEL,
        DETUNE_PORT,
        GLIDE,
        MIX,
        MODE,
        Port::enabled(),
        Port::latency(),
        BEND,
        NOTE,
        TRACKING,
    ],
    presets: PRESETS,
    view: Some(View::new(ViewKind::Pitch)),
    face: Face::basic(
        "Expression-pedal pitch bends and harmonies",
        &["pedal", "toe", "heel", "mix", "detune", "glide", "mode"],
    ),
    hard_rt: true,
};
