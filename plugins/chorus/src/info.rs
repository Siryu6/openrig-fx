//! Descriptions of the two variants. Port indices and symbols are frozen
//! (see `ports-mono.lock` and `ports-stereo.lock`).

use orx_dsp::Smoothing;
use orx_plugin::tempo;
use orx_plugin::view::{View, ViewKind, Waveform};
use orx_plugin::{Choice, Class, Face, Meter, Param, PluginInfo, Port, Preset, Role, Unit, Version};

/// Voicings, in choice order
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Bbd = 0,
    Clean = 1,
}

impl Mode {
    pub(crate) fn from_value(v: i32) -> Self {
        if v == 1 { Mode::Clean } else { Mode::Bbd }
    }
}

const MODES: &[Choice] = &[Choice::new(0.0, "BBD"), Choice::new(1.0, "Clean")];

const RATE: Port = Port::param(
    "rate",
    "Rate",
    Param::float(0.8, 0.05, 10.0)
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
    Param::float(50.0, 0.0, 100.0)
        .unit(Unit::Percent)
        .smooth(Smoothing::Linear { ms: 20.0 })
        .role(Role::LfoDepth)
        .primary(2),
)
.comment("Sweep of the delay, up to 3 ms either side of 7 ms.");
const MIX: Port = Port::param(
    "mix",
    "Mix",
    Param::float(50.0, 0.0, 100.0)
        .unit(Unit::Percent)
        .smooth(Smoothing::Linear { ms: 20.0 })
        .role(Role::Mix)
        .primary(3),
)
.comment("Dry to wet at constant power: 50 % is the classic chorus, 100 % a vibrato.");
const TONE: Port = Port::param(
    "tone",
    "Tone",
    Param::float(75.0, 0.0, 100.0).unit(Unit::Percent).smooth(Smoothing::Linear { ms: 20.0 }).primary(5),
)
.comment("Low pass on the wet signal, from 1 kHz (0 %) to 16 kHz (100 %).");
const MODE: Port = Port::param("mode", "Mode", Param::choice(0.0, MODES).primary(4))
    .comment("BBD: companded, darker bucket-brigade line. Clean: full-band delay line.");
const NOISE: Port = Port::param("noise", "Noise", Param::toggle(false))
    .comment("Hiss of the bucket-brigade line, inside its compander (BBD only).");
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
        name: "Classic BBD",
        id: "classic-bbd",
        values: &[("mode", 0.0), ("rate", 0.8), ("depth", 55.0), ("mix", 50.0), ("tone", 70.0)],
    },
    Preset {
        name: "Lush Clean",
        id: "lush-clean",
        values: &[("mode", 1.0), ("rate", 0.45), ("depth", 75.0), ("mix", 50.0), ("tone", 85.0)],
    },
    Preset {
        name: "Slow Swirl",
        id: "slow-swirl",
        values: &[("mode", 0.0), ("rate", 0.2), ("depth", 100.0), ("mix", 50.0), ("tone", 65.0)],
    },
    Preset {
        name: "Subtle Doubler",
        id: "subtle-doubler",
        values: &[("mode", 1.0), ("rate", 0.15), ("depth", 20.0), ("mix", 40.0), ("tone", 90.0)],
    },
    Preset {
        name: "BBD Vibrato",
        id: "bbd-vibrato",
        values: &[("mode", 0.0), ("rate", 5.5), ("depth", 35.0), ("mix", 100.0), ("tone", 70.0)],
    },
    Preset {
        name: "Quarter Note Wobble",
        id: "quarter-wobble",
        values: &[("mode", 0.0), ("sync", 4.0), ("depth", 70.0), ("mix", 55.0), ("tone", 70.0)],
    },
];

const PRESETS_STEREO: &[Preset] = &[
    Preset {
        name: "Classic BBD",
        id: "classic-bbd",
        values: &[("mode", 0.0), ("rate", 0.8), ("depth", 55.0), ("mix", 50.0), ("tone", 70.0), ("spread", 90.0)],
    },
    Preset {
        name: "Wide Clean",
        id: "wide-clean",
        values: &[("mode", 1.0), ("rate", 0.45), ("depth", 75.0), ("mix", 50.0), ("tone", 85.0), ("spread", 180.0)],
    },
    Preset {
        name: "Slow Swirl",
        id: "slow-swirl",
        values: &[("mode", 0.0), ("rate", 0.2), ("depth", 100.0), ("mix", 50.0), ("tone", 65.0), ("spread", 120.0)],
    },
    Preset {
        name: "Subtle Doubler",
        id: "subtle-doubler",
        values: &[("mode", 1.0), ("rate", 0.15), ("depth", 20.0), ("mix", 40.0), ("tone", 90.0), ("spread", 180.0)],
    },
    Preset {
        name: "BBD Vibrato",
        id: "bbd-vibrato",
        values: &[("mode", 0.0), ("rate", 5.5), ("depth", 35.0), ("mix", 100.0), ("tone", 70.0), ("spread", 0.0)],
    },
];

const DESCRIPTION: &str = "Chorus with two voicings: BBD (the companded, darker bucket-brigade line of the classic compact choruses, optional hiss) and clean (a full-band delay line). Triangle LFO with rate, depth, tone and a constant-power mix up to a full vibrato; the LFO can follow the host tempo.";

/// OR Chorus (mono)
pub static MONO: PluginInfo = PluginInfo {
    uri: "https://openrig.eu/plugins/chorus",
    name: "OR Chorus",
    description: DESCRIPTION,
    class: Class::Chorus,
    version: Version::parse("0.2.1"),
    license: "GPL-3.0-or-later",
    ports: &[
        Port::audio_in("in", "In"),
        Port::audio_out("out", "Out"),
        RATE,
        SYNC_PORT,
        DEPTH,
        MIX,
        TONE,
        MODE,
        NOISE,
        OUTPUT,
        Port::enabled(),
        PHASE,
        EVENTS,
    ],
    presets: PRESETS_MONO,
    view: Some(VIEW),
    face: Face::basic(
        "BBD and clean chorus, tempo-synced",
        &["rate", "depth", "mix", "tone", "mode", "sync", "output"],
    ),
    hard_rt: true,
};

/// OR Chorus Stereo
pub static STEREO: PluginInfo = PluginInfo {
    uri: "https://openrig.eu/plugins/chorus-stereo",
    name: "OR Chorus Stereo",
    description: "Stereo version of OR Chorus: one voice per channel, the right channel's LFO a set phase after the left's for width.",
    class: Class::Chorus,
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
        MIX,
        TONE,
        MODE,
        NOISE,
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
        "Stereo BBD and clean chorus, tempo-synced",
        &["rate", "depth", "mix", "tone", "mode", "spread", "sync", "output"],
    ),
    hard_rt: true,
};
