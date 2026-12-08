//! Description of OR Hall. Port indices and symbols are frozen (see
//! `ports.lock`).

use orx_dsp::Smoothing;
use orx_plugin::view::{View, ViewKind};
use orx_plugin::{Choice, Class, Face, Param, PluginInfo, Port, Preset, Role, Unit, Version};

/// Longest pre-delay, ms
pub const MAX_PREDELAY_MS: f32 = 250.0;
/// Shortest and longest mid decay (RT60), s
pub const MIN_DECAY_S: f32 = 0.3;
pub const MAX_DECAY_S: f32 = 30.0;
/// Smallest and largest size, %
pub const MIN_SIZE: f32 = 50.0;
pub const MAX_SIZE: f32 = 150.0;
/// The ends of the wet filters' ranges that turn them off
pub const LOW_CUT_OFF: f32 = 20.0;
pub const HIGH_CUT_OFF: f32 = 20_000.0;

const MODES: &[Choice] = &[Choice::new(0.0, "Room"), Choice::new(1.0, "Hall"), Choice::new(2.0, "Cathedral")];

const MODE: Port = Port::param("mode", "Mode", Param::choice(1.0, MODES)).comment(
    "The space: a room (close walls, quick and dense), a concert hall (wide, smooth) or a cathedral (far stone walls, slow build, long bloom). Each has its own early reflections. A change fades the reverb out and back in.",
);
const SIZE: Port = Port::param(
    "size",
    "Size",
    Param::float(100.0, MIN_SIZE, MAX_SIZE).unit(Unit::Percent).smooth(Smoothing::Linear { ms: 1000.0 }),
)
.comment("Scales the space: the walls of the early reflections and the spacing of the echoes. The decay time stays as set. A change glides.");
const PREDELAY: Port = Port::param(
    "predelay",
    "Pre-delay",
    Param::float(20.0, 0.0, MAX_PREDELAY_MS).unit(Unit::Ms).role(Role::PreDelay).primary(3),
)
.comment(
    "Gap between the dry note and the start of the reverb. A change crossfades to the new time, without a pitch bend.",
);
const DECAY: Port = Port::param(
    "decay",
    "Decay",
    Param::float(2.5, MIN_DECAY_S, MAX_DECAY_S)
        .unit(Unit::S)
        .log()
        .smooth(Smoothing::Multiplicative { ms: 100.0 })
        .role(Role::Decay)
        .primary(1),
)
.comment("Time the reverb takes to fall by 60 dB at middle frequencies.");
const LOW_DECAY: Port = Port::param(
    "low_decay",
    "Low decay",
    Param::float(1.1, 0.25, 2.0).smooth(Smoothing::Multiplicative { ms: 100.0 }).role(Role::DecayLow),
)
.comment(
    "Decay of the lows as a multiple of Decay: above 1 is a warm, booming space, below 1 keeps the low end tight.",
);
const HIGH_DECAY: Port = Port::param(
    "high_decay",
    "Damping",
    Param::float(0.5, 0.1, 1.0).smooth(Smoothing::Multiplicative { ms: 100.0 }).role(Role::DecayHigh).primary(4),
)
.comment("Decay of the highs as a multiple of Decay: the air and the walls absorb the highs. Lower is darker.");
const CROSSOVER_LOW: Port = Port::param(
    "crossover_low",
    "Low crossover",
    Param::float(250.0, 50.0, 1000.0)
        .unit(Unit::Hz)
        .log()
        .smooth(Smoothing::Multiplicative { ms: 100.0 })
        .role(Role::CrossoverLow),
)
.comment("Frequency below which Low decay applies.");
const CROSSOVER_HIGH: Port = Port::param(
    "crossover_high",
    "High crossover",
    Param::float(4000.0, 1000.0, 12_000.0)
        .unit(Unit::Hz)
        .log()
        .smooth(Smoothing::Multiplicative { ms: 100.0 })
        .role(Role::CrossoverHigh),
)
.comment("Frequency above which Damping applies.");
const EARLY: Port = Port::param(
    "early",
    "Early",
    Param::float(50.0, 0.0, 100.0).unit(Unit::Percent).smooth(Smoothing::Linear { ms: 50.0 }),
)
.comment("Level of the early reflections, the first echoes off the walls that tell the size and shape of the space.");
const MODULATION: Port = Port::param(
    "modulation",
    "Modulation",
    Param::float(25.0, 0.0, 100.0).unit(Unit::Percent).smooth(Smoothing::Linear { ms: 100.0 }),
)
.comment(
    "Slow movement inside the reverb: smooths ringing on sustained notes, and adds a chorus-like shimmer when high.",
);
const LOW_CUT: Port = Port::param(
    "low_cut",
    "Low cut",
    Param::float(80.0, LOW_CUT_OFF, 1000.0).unit(Unit::Hz).log().smooth(Smoothing::Multiplicative { ms: 50.0 }),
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
const FREEZE: Port = Port::param("freeze", "Freeze", Param::toggle(false)).comment(
    "Holds the reverb as it is, endlessly, and lets no new sound in. Bypassing still lets it ring for up to 30 s.",
);

const VIEW: View = View::new(ViewKind::DecayCurve);

const PRESETS: &[Preset] = &[
    Preset {
        name: "Live Room",
        id: "room",
        values: &[("mode", 0.0), ("size", 100.0), ("decay", 0.8), ("predelay", 5.0), ("early", 70.0), ("mix", 20.0)],
    },
    Preset {
        name: "Concert Hall",
        id: "hall",
        values: &[
            ("mode", 1.0),
            ("size", 100.0),
            ("decay", 2.5),
            ("predelay", 20.0),
            ("high_decay", 0.5),
            ("mix", 25.0),
        ],
    },
    Preset {
        name: "Stone Cathedral",
        id: "cathedral",
        values: &[
            ("mode", 2.0),
            ("size", 120.0),
            ("decay", 6.0),
            ("predelay", 30.0),
            ("low_decay", 1.3),
            ("high_decay", 0.45),
            ("mix", 30.0),
        ],
    },
    Preset {
        name: "Ambient Wash",
        id: "ambient",
        values: &[
            ("mode", 2.0),
            ("size", 150.0),
            ("decay", 14.0),
            ("predelay", 60.0),
            ("early", 20.0),
            ("modulation", 70.0),
            ("low_cut", 200.0),
            ("mix", 45.0),
        ],
    },
];

/// OR Hall
pub static HALL: PluginInfo = PluginInfo {
    uri: "https://openrig.eu/plugins/hall",
    name: "OR Hall",
    description: "Room, hall and cathedral reverb: early reflections shaped for each space, then a dense, modulated eight-line late reverb with the decay set in seconds for the lows, the mids and the highs, size, pre-delay, filters on the reverb, freeze, and a tail that rings out when bypassed.",
    class: Class::Reverb,
    version: Version::parse("0.2.1"),
    license: "GPL-3.0-or-later",
    ports: &[
        Port::audio_in("in_l", "In L"),
        Port::audio_in("in_r", "In R"),
        Port::audio_out("out_l", "Out L"),
        Port::audio_out("out_r", "Out R"),
        MODE,
        SIZE,
        PREDELAY,
        DECAY,
        LOW_DECAY,
        HIGH_DECAY,
        CROSSOVER_LOW,
        CROSSOVER_HIGH,
        EARLY,
        MODULATION,
        LOW_CUT,
        HIGH_CUT,
        MIX,
        FREEZE,
        Port::enabled(),
    ],
    presets: PRESETS,
    view: Some(VIEW),
    face: Face::basic(
        "Room, hall or cathedral",
        &[
            "decay",
            "mix",
            "predelay",
            "high_decay",
            "mode",
            "size",
            "early",
            "low_decay",
            "crossover_low",
            "crossover_high",
            "modulation",
            "low_cut",
            "high_cut",
            "freeze",
        ],
    ),
    hard_rt: true,
};
