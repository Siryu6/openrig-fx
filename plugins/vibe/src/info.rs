//! Descriptions of the two variants. Port indices and symbols are frozen
//! (see `ports-mono.lock` and `ports-stereo.lock`).

use orx_dsp::Smoothing;
use orx_plugin::tempo;
use orx_plugin::view::{View, ViewKind, Waveform};
use orx_plugin::{Choice, Class, Face, Meter, Param, PluginInfo, Port, Preset, Role, Unit, Version};

/// Voicings, in choice order
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Chorus = 0,
    Vibrato = 1,
}

impl Mode {
    pub(crate) fn from_value(v: i32) -> Self {
        if v == 1 { Mode::Vibrato } else { Mode::Chorus }
    }
}

const MODES: &[Choice] = &[Choice::new(0.0, "Chorus"), Choice::new(1.0, "Vibrato")];

const SPEED: Port = Port::param(
    "speed",
    "Speed",
    Param::float(1.5, 0.2, 12.0)
        .unit(Unit::Hz)
        .log()
        .smooth(Smoothing::Multiplicative { ms: 50.0 })
        .role(Role::LfoRate)
        .primary(1),
)
.comment(
    "Lamp oscillator frequency when Sync is off. Faster, the lamp and photocell lag behind and the sweep narrows.",
);
const SYNC_PORT: Port = Port::param("sync", "Sync", Param::choice(0.0, &tempo::CHOICES).role(Role::LfoTempoDivision))
    .comment("Note value of one oscillator cycle at the host tempo; Off uses Speed.");
const INTENSITY: Port = Port::param(
    "intensity",
    "Intensity",
    Param::float(70.0, 0.0, 100.0)
        .unit(Unit::Percent)
        .smooth(Smoothing::Linear { ms: 20.0 })
        .role(Role::LfoDepth)
        .primary(2),
)
.comment("Swing of the lamp's drive: 0 % holds it half lit, 100 % sweeps it from dark to full.");
const MODE: Port = Port::param("mode", "Mode", Param::choice(0.0, MODES).primary(3))
    .comment("Chorus: the shifted signal mixed with the dry one, the throb. Vibrato: the shifted signal alone.");
const OUTPUT: Port = Port::param(
    "output",
    "Output",
    Param::float(0.0, -12.0, 6.0).unit(Unit::Db).smooth(Smoothing::Linear { ms: 20.0 }).role(Role::OutputGain),
);
const PHASE: Port = Port::meter("lfo_phase", "LFO phase", Meter::new(0.0, 1.0).role(Role::LfoPhase));
const EVENTS: Port = Port::events("events", "Events", false, true).comment("Host transport, for Sync.");

const VIEW: View = View::new(ViewKind::Lfo).waveform(Waveform::Sine);

const PRESETS_MONO: &[Preset] = &[
    Preset {
        name: "Classic Throb",
        id: "classic-throb",
        values: &[("mode", 0.0), ("speed", 1.5), ("intensity", 75.0)],
    },
    Preset { name: "Slow Swell", id: "slow-swell", values: &[("mode", 0.0), ("speed", 0.5), ("intensity", 100.0)] },
    Preset { name: "Fast Chop", id: "fast-chop", values: &[("mode", 0.0), ("speed", 7.0), ("intensity", 90.0)] },
    Preset {
        name: "Gentle Vibrato",
        id: "gentle-vibrato",
        values: &[("mode", 1.0), ("speed", 3.0), ("intensity", 45.0)],
    },
    Preset { name: "Deep Vibrato", id: "deep-vibrato", values: &[("mode", 1.0), ("speed", 5.5), ("intensity", 85.0)] },
    Preset {
        name: "Quarter Note Pulse",
        id: "quarter-pulse",
        values: &[("mode", 0.0), ("sync", 4.0), ("intensity", 85.0)],
    },
];

const PRESETS_STEREO: &[Preset] = &[
    Preset {
        name: "Classic Throb",
        id: "classic-throb",
        values: &[("mode", 0.0), ("speed", 1.5), ("intensity", 75.0)],
    },
    Preset { name: "Slow Swell", id: "slow-swell", values: &[("mode", 0.0), ("speed", 0.5), ("intensity", 100.0)] },
    Preset { name: "Deep Vibrato", id: "deep-vibrato", values: &[("mode", 1.0), ("speed", 5.5), ("intensity", 85.0)] },
];

const DESCRIPTION: &str = "Vibe in the manner of the late 1960s lamp-and-photocell pedals: four phase stages spread over the spectrum, swept by a lamp whose light rises fast and fades slowly, so the sweep throbs instead of gliding. Chorus mode mixes the shifted signal with the dry one, vibrato mode plays it alone; speed, intensity, and an oscillator that can follow the host tempo.";

/// OR Vibe (mono)
pub static MONO: PluginInfo = PluginInfo {
    uri: "https://openrig.eu/plugins/vibe",
    name: "OR Vibe",
    description: DESCRIPTION,
    class: Class::Modulator,
    version: Version::parse("0.2.1"),
    license: "GPL-3.0-or-later",
    ports: &[
        Port::audio_in("in", "In"),
        Port::audio_out("out", "Out"),
        SPEED,
        SYNC_PORT,
        INTENSITY,
        MODE,
        OUTPUT,
        Port::enabled(),
        PHASE,
        EVENTS,
    ],
    presets: PRESETS_MONO,
    view: Some(VIEW),
    face: Face::basic("Lamp-and-photocell vibe, chorus and vibrato", &["speed", "intensity", "mode", "sync", "output"]),
    hard_rt: true,
};

/// OR Vibe Stereo
pub static STEREO: PluginInfo = PluginInfo {
    uri: "https://openrig.eu/plugins/vibe-stereo",
    name: "OR Vibe Stereo",
    description: "Stereo version of OR Vibe: one lamp sweeps the phase stages of both channels together.",
    class: Class::Modulator,
    version: Version::parse("0.2.1"),
    license: "GPL-3.0-or-later",
    ports: &[
        Port::audio_in("in_l", "In L"),
        Port::audio_in("in_r", "In R"),
        Port::audio_out("out_l", "Out L"),
        Port::audio_out("out_r", "Out R"),
        SPEED,
        SYNC_PORT,
        INTENSITY,
        MODE,
        OUTPUT,
        Port::enabled(),
        PHASE,
        EVENTS,
    ],
    presets: PRESETS_STEREO,
    view: Some(VIEW),
    face: Face::basic("Stereo lamp-and-photocell vibe, linked", &["speed", "intensity", "mode", "sync", "output"]),
    hard_rt: true,
};
