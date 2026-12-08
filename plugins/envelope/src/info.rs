//! Description of OR Envelope Filter. Port indices and symbols are
//! frozen (see `ports.lock`).

use orx_dsp::Smoothing;
use orx_plugin::view::{View, ViewKind};
use orx_plugin::{Choice, Class, Face, Meter, Param, PluginInfo, Port, Preset, Role, Unit, Version};

const DIRECTIONS: &[Choice] = &[Choice::new(0.0, "Up"), Choice::new(1.0, "Down")];
const TYPES: &[Choice] = &[Choice::new(0.0, "Low pass"), Choice::new(1.0, "Band pass")];

const SENSITIVITY: Port =
    Port::param("sensitivity", "Sensitivity", Param::float(18.0, 0.0, 40.0).unit(Unit::Db).primary(1))
        .comment("Gain into the envelope follower: the higher, the further a soft note sweeps the filter.");
const LOW: Port = Port::param(
    "low",
    "Low",
    Param::float(200.0, 50.0, 1000.0)
        .unit(Unit::Hz)
        .log()
        .smooth(Smoothing::Multiplicative { ms: 50.0 })
        .role(Role::SweepLow),
)
.comment("Filter frequency with no envelope (Up), or at a full envelope (Down).");
const HIGH: Port = Port::param(
    "high",
    "High",
    Param::float(2500.0, 400.0, 8000.0)
        .unit(Unit::Hz)
        .log()
        .smooth(Smoothing::Multiplicative { ms: 50.0 })
        .role(Role::SweepHigh),
)
.comment("Filter frequency at a full envelope (Up), or with no envelope (Down). The sweep moves in equal octaves.");
const RESONANCE: Port = Port::param(
    "resonance",
    "Resonance",
    Param::float(5.0, 0.7, 12.0).log().smooth(Smoothing::Multiplicative { ms: 50.0 }).role(Role::Resonance).primary(2),
)
.comment("Q of the filter: the higher, the more vocal the quack.");
const DIRECTION: Port = Port::param("direction", "Direction", Param::choice(0.0, DIRECTIONS).primary(3))
    .comment("Up: playing harder opens the filter. Down: playing harder closes it.");
const TYPE: Port = Port::param("type", "Type", Param::choice(0.0, TYPES).primary(4))
    .comment("Low pass: the round sweep of the classic envelope filters. Band pass: thinner, more vocal.");
const ATTACK: Port =
    Port::param("attack", "Attack", Param::float(8.0, 1.0, 100.0).unit(Unit::Ms).log().role(Role::Attack))
        .comment("Time the envelope takes to rise 63 % of the way to a louder note.");
const RELEASE: Port =
    Port::param("release", "Release", Param::float(200.0, 20.0, 2000.0).unit(Unit::Ms).log().role(Role::Release))
        .comment("Time the envelope takes to fall 63 % of the way as a note fades.");
const MIX: Port = Port::param(
    "mix",
    "Mix",
    Param::float(100.0, 0.0, 100.0).unit(Unit::Percent).smooth(Smoothing::Linear { ms: 20.0 }).role(Role::Mix),
)
.comment("Share of the filtered signal; the rest is the dry input.");
const OUTPUT: Port = Port::param(
    "output",
    "Output",
    Param::float(0.0, -12.0, 12.0).unit(Unit::Db).smooth(Smoothing::Linear { ms: 20.0 }).role(Role::OutputGain),
);
const SWEEP: Port = Port::meter("sweep", "Sweep", Meter::new(0.0, 1.0).role(Role::SweepPosition))
    .comment("Where the envelope has taken the filter, 0 at Low to 1 at High.");

const PRESETS: &[Preset] = &[
    Preset {
        name: "Funk Quack",
        id: "funk-quack",
        values: &[
            ("type", 1.0),
            ("resonance", 7.0),
            ("sensitivity", 20.0),
            ("attack", 5.0),
            ("release", 150.0),
            ("low", 250.0),
            ("high", 2200.0),
        ],
    },
    Preset {
        name: "Smooth Up",
        id: "smooth-up",
        values: &[("type", 0.0), ("resonance", 4.0), ("sensitivity", 16.0), ("attack", 15.0), ("release", 400.0)],
    },
    Preset {
        name: "Down Sweep",
        id: "down-sweep",
        values: &[
            ("type", 0.0),
            ("direction", 1.0),
            ("resonance", 5.0),
            ("sensitivity", 12.0),
            ("low", 300.0),
            ("high", 3000.0),
        ],
    },
    Preset {
        name: "Bass Funk",
        id: "bass-funk",
        values: &[("type", 0.0), ("resonance", 6.0), ("sensitivity", 22.0), ("low", 80.0), ("high", 1200.0)],
    },
    Preset {
        name: "Bubbles",
        id: "bubbles",
        values: &[("type", 1.0), ("resonance", 10.0), ("sensitivity", 24.0), ("attack", 2.0), ("release", 60.0)],
    },
    Preset { name: "Touch Blend", id: "touch-blend", values: &[("type", 0.0), ("resonance", 3.0), ("mix", 50.0)] },
];

/// OR Envelope Filter
pub static ENVELOPE_FILTER: PluginInfo = PluginInfo {
    uri: "https://openrig.eu/plugins/envelope-filter",
    name: "OR Envelope Filter",
    description: "Envelope filter (auto-wah): an envelope follower on the playing sweeps a resonant low pass or band pass, up or down, so each note quacks as it is picked. Sensitivity, attack and release of the follower, the frequencies the sweep runs between, resonance, mix.",
    class: Class::Filter,
    version: Version::parse("0.2.1"),
    license: "GPL-3.0-or-later",
    ports: &[
        Port::audio_in("in", "In"),
        Port::audio_out("out", "Out"),
        SENSITIVITY,
        RESONANCE,
        LOW,
        HIGH,
        DIRECTION,
        TYPE,
        ATTACK,
        RELEASE,
        MIX,
        OUTPUT,
        Port::enabled(),
        SWEEP,
    ],
    presets: PRESETS,
    view: Some(View::new(ViewKind::Sweep)),
    face: Face::basic(
        "Auto-wah, swept by the playing, up or down",
        &["sensitivity", "resonance", "direction", "type", "low", "high", "attack", "release", "mix", "output"],
    ),
    hard_rt: true,
};
