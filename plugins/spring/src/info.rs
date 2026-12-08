//! Description of OR Spring. Port indices and symbols are frozen (see
//! `ports.lock`).

use orx_dsp::Smoothing;
use orx_plugin::view::{View, ViewKind};
use orx_plugin::{Choice, Class, Face, Param, PluginInfo, Port, Preset, Role, Unit, Version};

/// Shortest and longest reverberation time, s
pub const MIN_DECAY_S: f32 = 0.5;
pub const MAX_DECAY_S: f32 = 8.0;
/// The ends of the wet filters' ranges that turn them off
pub const LOW_CUT_OFF: f32 = 20.0;
pub const HIGH_CUT_OFF: f32 = 20_000.0;

const SPRINGS: &[Choice] = &[Choice::new(1.0, "1"), Choice::new(2.0, "2"), Choice::new(3.0, "3")];

const DWELL: Port = Port::param(
    "dwell",
    "Dwell",
    Param::float(5.0, 0.0, 10.0).smooth(Smoothing::Linear { ms: 50.0 }).primary(3),
)
.comment(
    "How hard the driver pushes the springs: more reverb, then a squashed, gritty splash near the top, like the dwell knob of an amp's reverb unit.",
);
const DECAY: Port = Port::param(
    "decay",
    "Decay",
    Param::float(2.0, MIN_DECAY_S, MAX_DECAY_S)
        .unit(Unit::S)
        .log()
        .smooth(Smoothing::Multiplicative { ms: 100.0 })
        .role(Role::Decay)
        .primary(1),
)
.comment("Time the reverb takes to fall by 60 dB below the drip; the drip itself fades a little faster.");
const TENSION: Port = Port::param(
    "tension",
    "Tension",
    Param::float(50.0, 0.0, 100.0).unit(Unit::Percent).smooth(Smoothing::Linear { ms: 200.0 }),
)
.comment("Loose springs (low) are slow, long chirps and a deep boing; tight springs (high) are quicker and brighter.");
const DRIP: Port = Port::param(
    "drip",
    "Drip",
    Param::float(40.0, 0.0, 100.0).unit(Unit::Percent).smooth(Smoothing::Linear { ms: 50.0 }).primary(4),
)
.comment("Level of the bright, falling chirps above the springs' transition: the wet surf drip.");
const SPRING_COUNT: Port = Port::param("springs", "Springs", Param::choice(2.0, SPRINGS)).comment(
    "Springs in the tank. One is the plainest and most metallic; two and three are denser and spread to stereo.",
);
const LOW_CUT: Port = Port::param(
    "low_cut",
    "Low cut",
    Param::float(LOW_CUT_OFF, LOW_CUT_OFF, 1000.0).unit(Unit::Hz).log().smooth(Smoothing::Multiplicative { ms: 50.0 }),
)
.comment("High pass on the reverb only. Off at the minimum.");
const HIGH_CUT: Port = Port::param(
    "high_cut",
    "High cut",
    Param::float(HIGH_CUT_OFF, 1000.0, HIGH_CUT_OFF)
        .unit(Unit::Hz)
        .log()
        .smooth(Smoothing::Multiplicative { ms: 50.0 }),
)
.comment("Low pass on the reverb only. Off at the maximum.");
const MIX: Port = Port::param(
    "mix",
    "Mix",
    Param::float(25.0, 0.0, 100.0).unit(Unit::Percent).smooth(Smoothing::Linear { ms: 20.0 }).role(Role::Mix).primary(2),
)
.comment("Up to 50 % the dry signal stays at unity and the reverb rises; above, the dry signal falls, to reverb only at 100 %.");

const VIEW: View = View::new(ViewKind::DecayCurve);

const PRESETS: &[Preset] = &[
    Preset {
        name: "Amp Spring",
        id: "amp",
        values: &[("dwell", 5.0), ("decay", 2.0), ("tension", 50.0), ("drip", 35.0), ("springs", 3.0), ("mix", 22.0)],
    },
    Preset {
        name: "Surf Drip",
        id: "surf",
        values: &[("dwell", 8.5), ("decay", 3.0), ("tension", 40.0), ("drip", 85.0), ("springs", 2.0), ("mix", 45.0)],
    },
    Preset {
        name: "Dub Tank",
        id: "dub",
        values: &[
            ("dwell", 6.0),
            ("decay", 5.5),
            ("tension", 20.0),
            ("drip", 50.0),
            ("springs", 2.0),
            ("low_cut", 150.0),
            ("mix", 40.0),
        ],
    },
    Preset {
        name: "Short Single Spring",
        id: "short",
        values: &[("dwell", 4.0), ("decay", 0.9), ("tension", 75.0), ("drip", 20.0), ("springs", 1.0), ("mix", 20.0)],
    },
];

/// OR Spring
pub static SPRING: PluginInfo = PluginInfo {
    uri: "https://openrig.eu/plugins/spring",
    name: "OR Spring",
    description: "Spring reverb: the dispersive chirps of an amp's spring tank, with dwell driving the springs, tension, the bright drip, one to three springs spread to stereo, filters on the reverb, and a tail that rings out when bypassed.",
    class: Class::Reverb,
    version: Version::parse("0.2.1"),
    license: "GPL-3.0-or-later",
    ports: &[
        Port::audio_in("in_l", "In L"),
        Port::audio_in("in_r", "In R"),
        Port::audio_out("out_l", "Out L"),
        Port::audio_out("out_r", "Out R"),
        DWELL,
        DECAY,
        TENSION,
        DRIP,
        SPRING_COUNT,
        LOW_CUT,
        HIGH_CUT,
        MIX,
        Port::enabled(),
    ],
    presets: PRESETS,
    view: Some(VIEW),
    face: Face::basic(
        "A spring tank with drip",
        &["decay", "mix", "dwell", "drip", "tension", "springs", "low_cut", "high_cut"],
    ),
    hard_rt: true,
};
