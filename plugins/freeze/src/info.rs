//! Description of OR Freeze. Port indices and symbols are frozen (see
//! `ports.lock`).

use orx_dsp::Smoothing;
use orx_plugin::view::StreamContent;
use orx_plugin::{Choice, Class, Face, Meter, Param, PluginInfo, Port, Preset, Role, Stream, Unit, Version};

/// What the Freeze switch does, in choice order
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Frozen while the switch is on
    Momentary = 0,
    /// Each press freezes (and layers); holding the switch releases
    Latch = 1,
}

impl Mode {
    pub(crate) fn from_value(v: i32) -> Self {
        if v == 1 { Mode::Latch } else { Mode::Momentary }
    }
}

const MODES: &[Choice] = &[Choice::new(0.0, "Momentary"), Choice::new(1.0, "Latch")];

/// Most layers held at once; a press beyond lets the quietest go
pub const MAX_LAYERS: usize = 8;
/// In Latch, holding the switch this long releases everything, seconds
pub const HOLD_TO_RELEASE_S: f64 = 0.5;
/// Values of the spectrum stream (log-spaced bins, 20 Hz to 20 kHz)
pub const SPECTRUM_BINS: usize = 64;

const FREEZE: Port = Port::param("freeze", "Freeze", Param::toggle(false).primary(1)).comment(
    "The footswitch. Momentary: frozen while on (hold a momentary switch, or tap a latching one on and off). Latch: each press freezes the note just played, on top of what is held; hold the switch half a second to let everything go.",
);
const MODE: Port = Port::param("mode", "Mode", Param::choice(0.0, MODES))
    .comment("How the Freeze switch acts: Momentary (frozen while on) or Latch (press to freeze and layer, hold to release; needs a momentary footswitch).");
const ATTACK: Port = Port::param(
    "attack",
    "Attack",
    Param::float(80.0, 20.0, 5000.0).unit(Unit::Ms).log().role(Role::Attack).primary(3),
)
.comment("Time the frozen sound takes to fade in after a press: short to catch the note, long to swell into a pad.");
const RELEASE: Port = Port::param(
    "release",
    "Release",
    Param::float(600.0, 50.0, 10_000.0).unit(Unit::Ms).log().role(Role::Release).primary(4),
)
.comment("Time the frozen sound takes to fall 60 dB once released.");
const LAYER: Port = Port::param("layer", "Layer", Param::toggle(true))
    .comment("A new freeze adds onto the sound held (off: it replaces it, crossfading over the attack).");
const LAYER_DECAY: Port = Port::param("layer_decay", "Layer Decay", Param::float(3.0, 0.0, 24.0).unit(Unit::Db))
    .comment("Level the layers already held lose at each new layer, so stacking does not build up without end.");
const TEXTURE: Port =
    Port::param("texture", "Texture", Param::float(15.0, 0.0, 100.0).unit(Unit::Percent).primary(5)).comment(
        "Movement inside the frozen sound: 0 holds the note exactly as played, higher values drift its partials into a shimmering wash.",
    );
const TONE: Port = Port::param("tone", "Tone", Param::float(0.0, -100.0, 100.0).unit(Unit::Percent))
    .comment("Colour of the frozen sound: left darkens it (low pass down to 400 Hz), right thins it (high pass up to 800 Hz), centre leaves it as played.");
const LEVEL: Port = Port::param(
    "level",
    "Level",
    Param::float(100.0, 0.0, 150.0).unit(Unit::Percent).smooth(Smoothing::Linear { ms: 20.0 }).primary(2),
)
.comment("Level of the frozen sound; 100 % is the level of the note captured.");
const DRY: Port = Port::param(
    "dry",
    "Dry",
    Param::float(100.0, 0.0, 100.0).unit(Unit::Percent).smooth(Smoothing::Linear { ms: 20.0 }),
)
.comment("Level of the live signal, frozen or not.");
const FROZEN: Port = Port::meter("frozen", "Frozen", Meter::new(0.0, 1.0))
    .comment("Gain of the loudest layer now, 0 to 1: a footswitch light for the Latch mode, where the switch does not show the state.");
const LAYERS: Port = Port::meter("layers", "Layers", Meter::new(0.0, MAX_LAYERS as f32))
    .comment("Layers held now (released ones not counted).");

const PRESETS: &[Preset] = &[
    Preset {
        name: "Sustainer",
        id: "sustainer",
        values: &[("mode", 0.0), ("attack", 60.0), ("release", 500.0), ("texture", 10.0)],
    },
    Preset {
        name: "Hard Cut",
        id: "hard-cut",
        values: &[("mode", 0.0), ("attack", 20.0), ("release", 50.0), ("texture", 0.0)],
    },
    Preset {
        name: "Ambient Pad",
        id: "ambient-pad",
        values: &[
            ("mode", 1.0),
            ("attack", 1200.0),
            ("release", 4000.0),
            ("layer_decay", 3.0),
            ("texture", 40.0),
            ("tone", -35.0),
            ("level", 80.0),
        ],
    },
    Preset {
        name: "Drone Stack",
        id: "drone-stack",
        values: &[
            ("mode", 1.0),
            ("attack", 400.0),
            ("release", 3000.0),
            ("layer_decay", 1.5),
            ("texture", 25.0),
            ("tone", -15.0),
            ("level", 70.0),
        ],
    },
    Preset {
        name: "Glass Swell",
        id: "glass-swell",
        values: &[("mode", 0.0), ("attack", 2500.0), ("release", 2500.0), ("texture", 65.0), ("tone", 25.0)],
    },
    Preset {
        name: "Under the Solo",
        id: "under-the-solo",
        values: &[
            ("mode", 1.0),
            ("attack", 800.0),
            ("release", 3000.0),
            ("layer", 0.0),
            ("texture", 30.0),
            ("tone", 40.0),
            ("level", 60.0),
        ],
    },
];

/// OR Freeze
pub static FREEZE_INFO: PluginInfo = PluginInfo {
    uri: "https://openrig.eu/plugins/freeze",
    name: "OR Freeze",
    description: "Freeze and sustainer on a footswitch: holds the note or chord played just before the press for as long as you like, with no loop and no seam (a spectral freeze). Momentary or latched, attack and release fades, layers that stack and fade as new ones come, texture from still to shimmering, tone, frozen and dry levels.",
    class: Class::Spectral,
    version: Version::parse("0.2.0"),
    license: "GPL-3.0-or-later",
    ports: &[
        Port::audio_in("in", "In"),
        Port::audio_out("out", "Out"),
        FREEZE,
        MODE,
        ATTACK,
        RELEASE,
        LAYER,
        LAYER_DECAY,
        TEXTURE,
        TONE,
        LEVEL,
        DRY,
        Port::enabled(),
        FROZEN,
        LAYERS,
        Port::stream(
            "spectrum",
            "Frozen spectrum",
            Stream { content: StreamContent::Spectrum, length: SPECTRUM_BINS as u32, channels: 1, max_rate: 15.0 },
        )
        .comment("Spectrum of the sound held, for a host that draws it."),
    ],
    presets: PRESETS,
    view: None,
    face: Face::basic(
        "Holds the note you play, layer on layer",
        &["level", "dry", "attack", "release", "texture", "tone", "layer_decay", "mode", "layer", "freeze"],
    ),
    hard_rt: true,
};
