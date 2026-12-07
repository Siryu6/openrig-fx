//! Description of OR Rotary. Port indices and symbols are frozen (see
//! `ports.lock`).

use orx_dsp::Smoothing;
use orx_plugin::view::{StreamContent, View, ViewKind, Waveform};
use orx_plugin::{Class, Face, Meter, Param, PluginInfo, Port, Preset, Role, Stream, Unit, Version};

/// Values of one cycle of the horn's gain, per microphone
pub(crate) const CYCLE: usize = 64;

const FAST: Port = Port::param("fast", "Fast", Param::toggle(false).primary(1)).comment(
    "Off: chorale, the slow speed. On: tremolo, the fast speed. The rotors speed up and slow down with their own inertia, the horn in under a second, the drum in a few. Assign it to a latching footswitch.",
);
const BRAKE: Port = Port::param("brake", "Brake", Param::toggle(false).primary(4)).comment(
    "Stops both rotors, each with its inertia, as the brake of later cabinets: a still two-way speaker. Off, they spin up to the selected speed again.",
);
const DRIVE: Port = Port::param(
    "drive",
    "Drive",
    Param::float(0.0, 0.0, 100.0).unit(Unit::Percent).smooth(Smoothing::Linear { ms: 30.0 }).primary(2),
)
.comment("Breakup of the cabinet's tube amplifier before the crossover: 0 % is clean, low settings warm, high settings growl.");
const BALANCE: Port = Port::param(
    "balance",
    "Horn/drum",
    Param::float(0.0, -12.0, 12.0).unit(Unit::Db).smooth(Smoothing::Linear { ms: 30.0 }).primary(3),
)
.comment("Level of the horn against the drum: positive brings the horn up and the drum down by half each.");
const SPREAD: Port = Port::param(
    "spread",
    "Mic spread",
    Param::float(120.0, 0.0, 180.0).unit(Unit::Degrees).smooth(Smoothing::Linear { ms: 200.0 }),
)
.comment("Angle between the two horn microphones around the cabinet: 0° is mono, 180° puts them on both sides.");
const DISTANCE: Port = Port::param(
    "distance",
    "Mic distance",
    Param::float(20.0, 0.0, 100.0).unit(Unit::Percent).smooth(Smoothing::Linear { ms: 200.0 }),
)
.comment(
    "From close miking (0 %, 45 cm from the rotors' axis), choppy and wide, to the room (100 %, 1.8 m), smoother.",
);
const CABINET: Port = Port::param(
    "cabinet",
    "Cabinet",
    Param::float(50.0, 0.0, 100.0).unit(Unit::Percent).smooth(Smoothing::Linear { ms: 30.0 }),
)
.comment("Reflections of the horn and the drum on the cabinet's walls, each with its own Doppler shift: 0 % is the rotors alone.");
const SLOW_RATE: Port =
    Port::param("slow_rate", "Slow speed", Param::float(0.8, 0.3, 2.0).unit(Unit::Hz).log().role(Role::LfoRate))
        .comment(
            "Horn turns per second in chorale (0.8 Hz, 48 rpm, as measured on a 122); the drum turns at 83 % of it.",
        );
const FAST_RATE: Port = Port::param("fast_rate", "Fast speed", Param::float(6.67, 4.0, 9.0).unit(Unit::Hz).log())
    .comment(
        "Horn turns per second in tremolo (6.67 Hz, 400 rpm, as measured on a 122); the drum turns at 85.5 % of it.",
    );
const INERTIA: Port = Port::param(
    "inertia",
    "Inertia",
    Param::float(100.0, 25.0, 400.0).unit(Unit::Percent).log(),
)
.comment(
    "Scales the time the rotors take to change speed: 100 % is a horn's 0.22 s up and 0.33 s down and a drum's 2.7 s up and 1.5 s down; about 70 % matches a measured 122XB, about 150 % the model of Herrera, Hanson and Abel.",
);
const OUTPUT: Port = Port::param(
    "output",
    "Output",
    Param::float(0.0, -12.0, 6.0).unit(Unit::Db).smooth(Smoothing::Linear { ms: 20.0 }).role(Role::OutputGain),
);
const PHASE: Port = Port::meter("lfo_phase", "Horn angle", Meter::new(0.0, 1.0).role(Role::LfoPhase))
    .comment("Horn angle, turns: 0 when it faces the front of the cabinet.");
const HORN_SPEED: Port = Port::meter("horn_speed", "Horn speed", Meter::new(0.0, 9.0).unit(Unit::Hz))
    .comment("Horn turns per second now, ramping between the two speeds.");
const DRUM_SPEED: Port = Port::meter("drum_speed", "Drum speed", Meter::new(0.0, 9.0).unit(Unit::Hz))
    .comment("Drum turns per second now, ramping between the two speeds.");
const STREAM: Port = Port::stream(
    "cycle",
    "Horn cycle",
    Stream { content: StreamContent::ModulationCycle, length: CYCLE as u32, channels: 2, max_rate: 30.0 },
)
.comment("Gain of the horn's direct sound at each microphone over one turn; the position is the horn angle.");

const VIEW: View = View::new(ViewKind::Lfo).waveform(Waveform::Sine);

const PRESETS: &[Preset] = &[
    Preset {
        name: "Organ Classic",
        id: "organ-classic",
        values: &[("fast", 0.0), ("drive", 25.0), ("spread", 120.0), ("distance", 20.0), ("cabinet", 60.0)],
    },
    Preset {
        name: "Guitar Subtle",
        id: "guitar-subtle",
        values: &[
            ("fast", 0.0),
            ("slow_rate", 0.6),
            ("drive", 0.0),
            ("balance", 3.0),
            ("spread", 90.0),
            ("distance", 45.0),
            ("cabinet", 40.0),
        ],
    },
    Preset {
        name: "Fast Whirl",
        id: "fast-whirl",
        values: &[("fast", 1.0), ("drive", 15.0), ("spread", 150.0), ("distance", 15.0), ("cabinet", 60.0)],
    },
    Preset { name: "Brake", id: "brake", values: &[("brake", 1.0), ("drive", 20.0), ("cabinet", 50.0)] },
    Preset {
        name: "Driven",
        id: "driven",
        values: &[("fast", 1.0), ("drive", 75.0), ("balance", -2.0), ("distance", 10.0), ("cabinet", 50.0)],
    },
];

/// OR Rotary
pub static ROTARY: PluginInfo = PluginInfo {
    uri: "https://openrig.eu/plugins/rotary",
    name: "OR Rotary",
    description: "Rotary speaker in the manner of the classic organ cabinets: a crossover splits the signal between a spinning horn and a spinning drum, each heard with its Doppler shift, its rising and falling level, and the horn's treble beaming past the microphones. Chorale and tremolo speeds with the rotors' own inertia, a brake, the tube amplifier's breakup, two microphones with their distance and spread, the cabinet's reflections. Mono in, stereo out.",
    class: Class::Modulator,
    version: Version::parse("0.2.0"),
    license: "GPL-3.0-or-later",
    ports: &[
        Port::audio_in("in", "In"),
        Port::audio_out("out_l", "Out L"),
        Port::audio_out("out_r", "Out R"),
        FAST,
        BRAKE,
        DRIVE,
        BALANCE,
        SPREAD,
        DISTANCE,
        CABINET,
        SLOW_RATE,
        FAST_RATE,
        INERTIA,
        OUTPUT,
        Port::enabled(),
        PHASE,
        HORN_SPEED,
        DRUM_SPEED,
        STREAM,
    ],
    presets: PRESETS,
    view: Some(VIEW),
    face: Face::basic(
        "Spinning horn and drum, chorale to tremolo",
        &[
            "fast",
            "drive",
            "balance",
            "brake",
            "distance",
            "spread",
            "cabinet",
            "slow_rate",
            "fast_rate",
            "inertia",
            "output",
        ],
    ),
    hard_rt: true,
};
