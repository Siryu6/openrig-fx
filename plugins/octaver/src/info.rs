//! Description of OR Octaver. Port indices and symbols are frozen (see
//! `ports.lock`).

use orx_dsp::Smoothing;
use orx_plugin::{Choice, Class, Face, Meter, Param, PluginInfo, Port, Preset, Role, Unit, Version};

/// How the octaves are made, in choice order
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Flip-flop dividers on the tracked fundamental: single notes, no
    /// latency
    Analog = 0,
    /// Pitch-shifted voices from one analysis: chords, 6 ms of latency
    Poly = 1,
}

impl Mode {
    pub const ALL: [Mode; 2] = [Mode::Analog, Mode::Poly];

    pub(crate) fn from_value(v: i32) -> Self {
        if v == 1 { Mode::Poly } else { Mode::Analog }
    }
}

const MODES: &[Choice] = &[Choice::new(0.0, "Analog"), Choice::new(1.0, "Poly")];

const LEVEL: Smoothing = Smoothing::Linear { ms: 30.0 };

const MODE: Port = Port::param("mode", "Mode", Param::choice(0.0, MODES).primary(1)).comment(
    "Analog: the sub-octaves of the classic analog octave pedals, flip-flops dividing the tracked fundamental: fat and immediate (no latency), for single notes; chords make it glitch, as on the originals. Poly: the octaves pitch-shifted from the guitar's own waveform, chords included, at 6 ms of latency (the direct signal is delayed alike).",
);
const DIRECT: Port =
    Port::param("direct", "Direct", Param::float(100.0, 0.0, 100.0).unit(Unit::Percent).smooth(LEVEL).primary(2))
        .comment("Level of the guitar itself.");
const SUB1: Port =
    Port::param("sub1", "Oct -1", Param::float(70.0, 0.0, 100.0).unit(Unit::Percent).smooth(LEVEL).primary(3))
        .comment("Level of the octave below.");
const SUB2: Port =
    Port::param("sub2", "Oct -2", Param::float(0.0, 0.0, 100.0).unit(Unit::Percent).smooth(LEVEL).primary(4))
        .comment("Level of two octaves below.");
const UP: Port =
    Port::param("up", "Oct +1", Param::float(0.0, 0.0, 100.0).unit(Unit::Percent).smooth(LEVEL).primary(5)).comment(
        "Level of the octave above. Analog: the tracked fundamental full-wave rectified, the ringing octave-up of fuzz pedals. Poly: a clean octave above.",
    );
const TONE: Port = Port::param(
    "tone",
    "Tone",
    Param::float(2000.0, 300.0, 8000.0).unit(Unit::Hz).log().smooth(Smoothing::Multiplicative { ms: 50.0 }).primary(6),
)
.comment("Low pass on the octaves (not on the direct signal): low for a round synth-like sub, high for more edge.");
const NOTE: Port = Port::meter("note", "Note", Meter::new(0.0, 127.0).role(Role::DetectedNote))
    .comment("Note the tracker follows, MIDI note number; 0 when there is no clear pitch.");
const TRACKING: Port = Port::meter("tracking", "Tracking", Meter::new(0.0, 1.0).role(Role::TrackingQuality))
    .comment("How periodic the input is, 0 to 1: a single note near 1, a chord or noise lower.");

const PRESETS: &[Preset] = &[
    Preset { name: "Classic Sub", id: "classic-sub", values: &[("sub1", 70.0), ("tone", 1500.0)] },
    Preset {
        name: "Fat Bottom",
        id: "fat-bottom",
        values: &[("direct", 80.0), ("sub1", 80.0), ("sub2", 50.0), ("tone", 900.0)],
    },
    Preset {
        name: "Synth Bass",
        id: "synth-bass",
        values: &[("direct", 0.0), ("sub1", 100.0), ("sub2", 40.0), ("tone", 700.0)],
    },
    Preset {
        name: "Ring Up",
        id: "ring-up",
        values: &[("direct", 70.0), ("sub1", 0.0), ("up", 80.0), ("tone", 5000.0)],
    },
    Preset {
        name: "Twelve String",
        id: "twelve-string",
        values: &[("mode", 1.0), ("sub1", 0.0), ("up", 45.0), ("tone", 8000.0)],
    },
    Preset { name: "Poly Sub", id: "poly-sub", values: &[("mode", 1.0), ("sub1", 75.0), ("tone", 2500.0)] },
    Preset {
        name: "Organ",
        id: "organ",
        values: &[("mode", 1.0), ("direct", 80.0), ("sub1", 60.0), ("sub2", 25.0), ("up", 45.0), ("tone", 5000.0)],
    },
];

/// OR Octaver
pub static OCTAVER: PluginInfo = PluginInfo {
    uri: "https://openrig.eu/plugins/octaver",
    name: "OR Octaver",
    description: "Octaves below and above the guitar, two ways. Analog: flip-flops divide the tracked fundamental by two and four, as in the classic analog octave pedals, for fat, immediate sub-octaves under single notes, gated as the note fades. Poly: the octaves pitch-shifted from the guitar's own waveform, one analysis feeding three voices, so chords come through at 6 ms of latency (reported to the host). Direct, two octaves down, one up, tone on the octaves.",
    class: Class::Pitch,
    version: Version::parse("0.2.0"),
    license: "GPL-3.0-or-later",
    ports: &[
        Port::audio_in("in", "In"),
        Port::audio_out("out", "Out"),
        MODE,
        DIRECT,
        SUB1,
        SUB2,
        UP,
        TONE,
        Port::enabled(),
        Port::latency(),
        NOTE,
        TRACKING,
    ],
    presets: PRESETS,
    view: None,
    face: Face::basic("Analog sub-octaves and polyphonic octaves", &["mode", "direct", "sub1", "sub2", "up", "tone"]),
    hard_rt: true,
};
