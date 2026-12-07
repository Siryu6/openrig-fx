//! Descriptions of the two variants. Port indices and symbols are frozen
//! (see `ports-mono.lock` and `ports-stereo.lock`).

use orx_dsp::Smoothing;
use orx_plugin::tempo;
use orx_plugin::view::{View, ViewKind, Waveform};
use orx_plugin::{Choice, Class, Face, Meter, Param, PluginInfo, Port, Preset, Role, Unit, Version};

/// Voicings, in choice order
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Script = 0,
    Modern = 1,
}

impl Mode {
    pub(crate) fn from_value(v: i32) -> Self {
        if v == 1 { Mode::Modern } else { Mode::Script }
    }
}

const MODES: &[Choice] = &[Choice::new(0.0, "Script"), Choice::new(1.0, "Modern")];
const STAGES: &[Choice] = &[
    Choice::new(4.0, "4 stages"),
    Choice::new(6.0, "6 stages"),
    Choice::new(8.0, "8 stages"),
    Choice::new(12.0, "12 stages"),
];

const RATE: Port = Port::param(
    "rate",
    "Rate",
    Param::float(0.5, 0.05, 10.0)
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
    Param::float(80.0, 0.0, 100.0)
        .unit(Unit::Percent)
        .smooth(Smoothing::Linear { ms: 20.0 })
        .role(Role::LfoDepth)
        .primary(2),
)
.comment("Width of the sweep: 0 % holds the notches in the middle of the range.");
const FEEDBACK: Port = Port::param(
    "feedback",
    "Feedback",
    Param::float(30.0, 0.0, 85.0)
        .unit(Unit::Percent)
        .smooth(Smoothing::Linear { ms: 20.0 })
        .role(Role::Feedback)
        .primary(3),
)
.comment("Share of the stages' output fed back to their input, sharpening the peaks (Modern only).");
const STAGES_PORT: Port = Port::param("stages", "Stages", Param::choice(4.0, STAGES).primary(5))
    .comment("All-pass stages: two notches per four stages (Modern only; Script has four).");
const MODE: Port = Port::param("mode", "Mode", Param::choice(1.0, MODES).primary(4)).comment(
    "Script: the four-stage, feedback-free phaser of the mid 1970s, swept linearly in hertz. Modern: 4 to 12 stages, feedback, a sweep even in octaves.",
);
const MIX: Port = Port::param(
    "mix",
    "Mix",
    Param::float(50.0, 0.0, 100.0).unit(Unit::Percent).smooth(Smoothing::Linear { ms: 20.0 }).role(Role::Mix),
)
.comment("50 % gives the deepest notches; 100 % is a vibrato.");
const OUTPUT: Port = Port::param(
    "output",
    "Output",
    Param::float(0.0, -12.0, 6.0).unit(Unit::Db).smooth(Smoothing::Linear { ms: 20.0 }).role(Role::OutputGain),
);
const PHASE: Port = Port::meter("lfo_phase", "LFO phase", Meter::new(0.0, 1.0).role(Role::LfoPhase));
const EVENTS: Port = Port::events("events", "Events", false, true).comment("Host transport, for Sync.");

const VIEW: View = View::new(ViewKind::Lfo).waveform(Waveform::Triangle);

const PRESETS_MONO: &[Preset] = &[
    Preset { name: "Script Slow", id: "script-slow", values: &[("mode", 0.0), ("rate", 0.6), ("depth", 100.0)] },
    Preset { name: "Script Fast", id: "script-fast", values: &[("mode", 0.0), ("rate", 4.5), ("depth", 100.0)] },
    Preset {
        name: "Modern Swoosh",
        id: "modern-swoosh",
        values: &[("mode", 1.0), ("stages", 8.0), ("feedback", 60.0), ("rate", 0.3), ("depth", 90.0)],
    },
    Preset {
        name: "Deep Twelve",
        id: "deep-twelve",
        values: &[("mode", 1.0), ("stages", 12.0), ("feedback", 40.0), ("rate", 0.15), ("depth", 100.0)],
    },
    Preset {
        name: "Resonant Six",
        id: "resonant-six",
        values: &[("mode", 1.0), ("stages", 6.0), ("feedback", 80.0), ("rate", 0.8), ("depth", 70.0)],
    },
    Preset {
        name: "One Bar Sweep",
        id: "bar-sweep",
        values: &[("mode", 1.0), ("stages", 8.0), ("feedback", 50.0), ("sync", 1.0), ("depth", 100.0)],
    },
    Preset {
        name: "Phase Vibrato",
        id: "phase-vibrato",
        values: &[("mode", 1.0), ("stages", 4.0), ("feedback", 0.0), ("rate", 5.0), ("depth", 60.0), ("mix", 100.0)],
    },
];

const PRESETS_STEREO: &[Preset] = &[
    Preset {
        name: "Script Slow",
        id: "script-slow",
        values: &[("mode", 0.0), ("rate", 0.6), ("depth", 100.0), ("spread", 90.0)],
    },
    Preset {
        name: "Modern Swoosh",
        id: "modern-swoosh",
        values: &[("mode", 1.0), ("stages", 8.0), ("feedback", 60.0), ("rate", 0.3), ("depth", 90.0), ("spread", 90.0)],
    },
    Preset {
        name: "Wide Twelve",
        id: "wide-twelve",
        values: &[
            ("mode", 1.0),
            ("stages", 12.0),
            ("feedback", 40.0),
            ("rate", 0.15),
            ("depth", 100.0),
            ("spread", 180.0),
        ],
    },
    Preset {
        name: "Resonant Six",
        id: "resonant-six",
        values: &[("mode", 1.0), ("stages", 6.0), ("feedback", 80.0), ("rate", 0.8), ("depth", 70.0), ("spread", 60.0)],
    },
];

const DESCRIPTION: &str = "Phaser with two voicings: Script (the four-stage, feedback-free phaser of the mid 1970s) and Modern (4, 6, 8 or 12 stages, feedback, a sweep even in octaves from 100 Hz to 4 kHz). Triangle LFO with rate and depth, mix up to a vibrato; the LFO can follow the host tempo.";

/// OR Phaser (mono)
pub static MONO: PluginInfo = PluginInfo {
    uri: "https://openrig.eu/plugins/phaser",
    name: "OR Phaser",
    description: DESCRIPTION,
    class: Class::Phaser,
    version: Version::parse("0.2.0"),
    license: "GPL-3.0-or-later",
    ports: &[
        Port::audio_in("in", "In"),
        Port::audio_out("out", "Out"),
        RATE,
        SYNC_PORT,
        DEPTH,
        FEEDBACK,
        STAGES_PORT,
        MODE,
        MIX,
        OUTPUT,
        Port::enabled(),
        PHASE,
        EVENTS,
    ],
    presets: PRESETS_MONO,
    view: Some(VIEW),
    face: Face::basic(
        "Script and modern phaser, 4 to 12 stages",
        &["rate", "depth", "feedback", "mode", "stages", "sync", "mix", "output"],
    ),
    hard_rt: true,
};

/// OR Phaser Stereo
pub static STEREO: PluginInfo = PluginInfo {
    uri: "https://openrig.eu/plugins/phaser-stereo",
    name: "OR Phaser Stereo",
    description: "Stereo version of OR Phaser: one phaser per channel, the right channel's LFO a set phase after the left's.",
    class: Class::Phaser,
    version: Version::parse("0.2.0"),
    license: "GPL-3.0-or-later",
    ports: &[
        Port::audio_in("in_l", "In L"),
        Port::audio_in("in_r", "In R"),
        Port::audio_out("out_l", "Out L"),
        Port::audio_out("out_r", "Out R"),
        RATE,
        SYNC_PORT,
        DEPTH,
        FEEDBACK,
        STAGES_PORT,
        MODE,
        MIX,
        OUTPUT,
        Port::param(
            "spread",
            "Spread",
            Param::float(90.0, 0.0, 180.0)
                .unit(Unit::Degrees)
                .smooth(Smoothing::Linear { ms: 20.0 })
                .role(Role::StereoPhase),
        )
        .comment("LFO phase of the right channel after the left."),
        Port::enabled(),
        PHASE,
        EVENTS,
    ],
    presets: PRESETS_STEREO,
    view: Some(VIEW),
    face: Face::basic(
        "Stereo script and modern phaser",
        &["rate", "depth", "feedback", "mode", "stages", "spread", "sync", "mix", "output"],
    ),
    hard_rt: true,
};
