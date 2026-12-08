//! Descriptions of the two variants. Port indices and symbols are frozen
//! (see `ports-mono.lock` and `ports-stereo.lock`).

use orx_dsp::Smoothing;
use orx_plugin::tempo;
use orx_plugin::view::{View, ViewKind, Waveform};
use orx_plugin::{Choice, Class, Face, Meter, Param, PluginInfo, Port, Preset, Role, Unit, Version};

/// Shortest and longest Manual, ms
pub const MANUAL_MIN_MS: f32 = 0.15;
pub const MANUAL_MAX_MS: f32 = 5.0;
/// Largest regeneration either way, percent
pub const FEEDBACK_MAX: f32 = 95.0;

/// Voicings, in choice order
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Bbd = 0,
    ThruZero = 1,
}

impl Mode {
    pub(crate) fn from_value(v: i32) -> Self {
        if v == 1 { Mode::ThruZero } else { Mode::Bbd }
    }
}

/// LFO waveforms, in choice order
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    Triangle = 0,
    Sine = 1,
}

impl Shape {
    pub(crate) fn from_value(v: i32) -> Self {
        if v == 1 { Shape::Sine } else { Shape::Triangle }
    }
}

const MODES: &[Choice] = &[Choice::new(0.0, "BBD"), Choice::new(1.0, "Thru-zero")];
/// Labels name `openrig:Waveform` terms, as the lfoWaveform role asks
const SHAPES: &[Choice] = &[Choice::new(0.0, "Triangle"), Choice::new(1.0, "Sine")];

const RATE: Port = Port::param(
    "rate",
    "Rate",
    Param::float(0.25, 0.05, 10.0)
        .unit(Unit::Hz)
        .log()
        .smooth(Smoothing::Multiplicative { ms: 50.0 })
        .role(Role::LfoRate)
        .primary(1),
)
.comment("LFO frequency when Sync is off.");
const SYNC_PORT: Port = Port::param("sync", "Sync", Param::choice(0.0, &tempo::CHOICES).role(Role::LfoTempoDivision))
    .comment("Note value of one LFO cycle at the host tempo; Off uses Rate.");
const DEPTH: Port = Port::param(
    "depth",
    "Depth",
    Param::float(70.0, 0.0, 100.0)
        .unit(Unit::Percent)
        .smooth(Smoothing::Linear { ms: 20.0 })
        .role(Role::LfoDepth)
        .primary(2),
)
.comment("BBD: how far the delay sweeps up from Manual, up to ten times it. Thru-zero: how far the delayed copy travels from Manual toward the dry signal; past 50 % it goes through it.");
const MANUAL: Port = Port::param(
    "manual",
    "Manual",
    Param::float(0.5, MANUAL_MIN_MS, MANUAL_MAX_MS).unit(Unit::Ms).log().smooth(Smoothing::Multiplicative { ms: 60.0 }).primary(3),
)
.comment("Delay at the bottom of the sweep, where the notches are highest (the first one at 1/(2·delay) in BBD mode, 1/delay in thru-zero).");
const FEEDBACK: Port = Port::param(
    "feedback",
    "Regen",
    Param::float(50.0, -FEEDBACK_MAX, FEEDBACK_MAX)
        .unit(Unit::Percent)
        .smooth(Smoothing::Linear { ms: 80.0 })
        .role(Role::Feedback)
        .primary(4),
)
.comment("Share of the delayed signal fed back into the line: positive rings on the peaks between the notches (metallic), negative hollows the sound. The input into the line is lowered as it rises, so the level stays even.");
const MIX: Port = Port::param(
    "mix",
    "Mix",
    Param::float(50.0, 0.0, 100.0).unit(Unit::Percent).smooth(Smoothing::Linear { ms: 20.0 }).role(Role::Mix),
)
.comment("Dry to delayed: 50 % gives the deepest notches, 100 % a vibrato.");
const MODE: Port = Port::param("mode", "Mode", Param::choice(0.0, MODES).primary(5)).comment(
    "BBD: the companded, band-limited bucket-brigade line of the analog flangers, no latency. Thru-zero: tape flanging, the dry signal delayed by 5 ms so the inverted copy can pass it; they cancel where they meet. Reports 5 ms of latency.",
);
const SHAPE: Port = Port::param("shape", "Shape", Param::choice(0.0, SHAPES).role(Role::LfoWaveform))
    .comment("LFO waveform: triangle, the even sweep of the analog flangers, or sine, which lingers at the ends.");
const OUTPUT: Port = Port::param(
    "output",
    "Output",
    Param::float(0.0, -12.0, 6.0).unit(Unit::Db).smooth(Smoothing::Linear { ms: 20.0 }).role(Role::OutputGain),
);
const PHASE: Port = Port::meter("lfo_phase", "LFO phase", Meter::new(0.0, 1.0).role(Role::LfoPhase));
const EVENTS: Port = Port::events("events", "Events", false, true).comment("Host transport, for Sync.");

const VIEW: View = View::new(ViewKind::Lfo).waveform(Waveform::Triangle);

const PRESETS_MONO: &[Preset] = &[
    Preset {
        name: "Classic Jet",
        id: "classic-jet",
        values: &[("mode", 0.0), ("rate", 0.12), ("depth", 90.0), ("manual", 0.3), ("feedback", 70.0), ("mix", 50.0)],
    },
    Preset {
        name: "Subtle",
        id: "subtle",
        values: &[
            ("mode", 0.0),
            ("rate", 0.35),
            ("depth", 40.0),
            ("manual", 1.5),
            ("feedback", 20.0),
            ("mix", 35.0),
            ("shape", 1.0),
        ],
    },
    Preset {
        name: "Metallic",
        id: "metallic",
        values: &[("mode", 0.0), ("rate", 0.5), ("depth", 35.0), ("manual", 0.25), ("feedback", 90.0), ("mix", 50.0)],
    },
    Preset {
        name: "Thru-Zero",
        id: "thru-zero",
        values: &[
            ("mode", 1.0),
            ("rate", 0.15),
            ("depth", 100.0),
            ("manual", 3.0),
            ("feedback", 0.0),
            ("mix", 50.0),
            ("shape", 1.0),
        ],
    },
];

const PRESETS_STEREO: &[Preset] = &[
    Preset {
        name: "Classic Jet",
        id: "classic-jet",
        values: &[
            ("mode", 0.0),
            ("rate", 0.12),
            ("depth", 90.0),
            ("manual", 0.3),
            ("feedback", 70.0),
            ("mix", 50.0),
            ("spread", 90.0),
        ],
    },
    Preset {
        name: "Subtle",
        id: "subtle",
        values: &[
            ("mode", 0.0),
            ("rate", 0.35),
            ("depth", 40.0),
            ("manual", 1.5),
            ("feedback", 20.0),
            ("mix", 35.0),
            ("shape", 1.0),
            ("spread", 180.0),
        ],
    },
    Preset {
        name: "Metallic",
        id: "metallic",
        values: &[
            ("mode", 0.0),
            ("rate", 0.5),
            ("depth", 35.0),
            ("manual", 0.25),
            ("feedback", 90.0),
            ("mix", 50.0),
            ("spread", 60.0),
        ],
    },
    Preset {
        name: "Thru-Zero",
        id: "thru-zero",
        values: &[
            ("mode", 1.0),
            ("rate", 0.15),
            ("depth", 100.0),
            ("manual", 3.0),
            ("feedback", 0.0),
            ("mix", 50.0),
            ("shape", 1.0),
            ("spread", 90.0),
        ],
    },
];

const DESCRIPTION: &str = "Flanger with two voicings: BBD (the companded, band-limited bucket-brigade line of the analog flangers, a jet sweep over a decade of delay) and thru-zero (tape flanging: the inverted copy passes through the delayed dry signal and cancels it). Manual, depth, regeneration either way, mix, triangle or sine LFO; the LFO can follow the host tempo.";

/// OR Flanger (mono)
pub static MONO: PluginInfo = PluginInfo {
    uri: "https://openrig.eu/plugins/flanger",
    name: "OR Flanger",
    description: DESCRIPTION,
    class: Class::Flanger,
    version: Version::parse("0.2.1"),
    license: "GPL-3.0-or-later",
    ports: &[
        Port::audio_in("in", "In"),
        Port::audio_out("out", "Out"),
        RATE,
        SYNC_PORT,
        DEPTH,
        MANUAL,
        FEEDBACK,
        MIX,
        MODE,
        SHAPE,
        OUTPUT,
        Port::enabled(),
        PHASE,
        EVENTS,
        Port::latency(),
    ],
    presets: PRESETS_MONO,
    view: Some(VIEW),
    face: Face::basic(
        "BBD and thru-zero flanger, tempo-synced",
        &["rate", "depth", "manual", "feedback", "mix", "mode", "shape", "sync", "output"],
    ),
    hard_rt: true,
};

/// OR Flanger Stereo
pub static STEREO: PluginInfo = PluginInfo {
    uri: "https://openrig.eu/plugins/flanger-stereo",
    name: "OR Flanger Stereo",
    description: "Stereo version of OR Flanger: one flanger per channel, the right channel's LFO a set phase after the left's.",
    class: Class::Flanger,
    version: Version::parse("0.2.1"),
    license: "GPL-3.0-or-later",
    ports: &[
        Port::audio_in("in_l", "In L"),
        Port::audio_in("in_r", "In R"),
        Port::audio_out("out_l", "Out L"),
        Port::audio_out("out_r", "Out R"),
        RATE,
        SYNC_PORT,
        DEPTH,
        MANUAL,
        FEEDBACK,
        MIX,
        MODE,
        SHAPE,
        OUTPUT,
        Port::param(
            "spread",
            "Spread",
            Param::float(90.0, 0.0, 180.0)
                .unit(Unit::Degrees)
                .smooth(Smoothing::Linear { ms: 200.0 })
                .role(Role::StereoPhase),
        )
        .comment("LFO phase of the right channel after the left."),
        Port::enabled(),
        PHASE,
        EVENTS,
        Port::latency(),
    ],
    presets: PRESETS_STEREO,
    view: Some(VIEW),
    face: Face::basic(
        "Stereo BBD and thru-zero flanger",
        &["rate", "depth", "manual", "feedback", "mix", "mode", "shape", "spread", "sync", "output"],
    ),
    hard_rt: true,
};
