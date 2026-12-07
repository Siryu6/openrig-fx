//! Description of OR Wah. Port indices and symbols are frozen (see
//! `ports.lock`).

use orx_dsp::Smoothing;
use orx_plugin::view::{View, ViewKind};
use orx_plugin::{Choice, Class, Face, Meter, Param, PluginInfo, Port, Preset, Role, Unit, Version};

/// Voicings, in choice order
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Voicing {
    Vintage = 0,
    Modern = 1,
}

impl Voicing {
    pub(crate) fn from_value(v: i32) -> Self {
        if v == 1 { Voicing::Modern } else { Voicing::Vintage }
    }
}

const VOICINGS: &[Choice] = &[Choice::new(0.0, "Vintage"), Choice::new(1.0, "Modern")];

const PEDAL: Port = Port::param(
    "pedal",
    "Pedal",
    Param::float(50.0, 0.0, 100.0).unit(Unit::Percent).role(Role::PedalPosition).primary(1),
)
.comment(
    "Pedal position, 0 % heel down to 100 % toe down: the control an expression pedal drives. Smoothed inside, so the 128 steps of a MIDI controller sweep without zipper noise.",
);
const VOICING: Port = Port::param("voicing", "Voicing", Param::choice(0.0, VOICINGS).primary(2)).comment(
    "Vintage: the classic inductor wah, a narrow vocal peak at the heel opening up toward the toe, no bass under it. Modern: an even Q along the sweep and the low end kept under the peak.",
);
const HEEL: Port = Port::param(
    "heel",
    "Heel",
    Param::float(350.0, 100.0, 1000.0)
        .unit(Unit::Hz)
        .log()
        .smooth(Smoothing::Multiplicative { ms: 50.0 })
        .role(Role::SweepLow),
)
.comment("Centre of the peak with the pedal heel down.");
const TOE: Port = Port::param(
    "toe",
    "Toe",
    Param::float(2200.0, 800.0, 5000.0)
        .unit(Unit::Hz)
        .log()
        .smooth(Smoothing::Multiplicative { ms: 50.0 })
        .role(Role::SweepHigh),
)
.comment("Centre of the peak with the pedal toe down. The centre moves in equal octaves along the travel.");
const RESONANCE: Port = Port::param(
    "resonance",
    "Resonance",
    Param::float(4.0, 1.0, 12.0).log().smooth(Smoothing::Multiplicative { ms: 50.0 }).role(Role::Resonance).primary(3),
)
.comment("Q of the peak in the middle of the travel; the voicing sets how it changes from heel to toe.");
const OUTPUT: Port = Port::param(
    "output",
    "Output",
    Param::float(0.0, -12.0, 12.0).unit(Unit::Db).smooth(Smoothing::Linear { ms: 20.0 }).role(Role::OutputGain),
);
const SWEEP: Port = Port::meter("sweep", "Sweep", Meter::new(0.0, 1.0).role(Role::SweepPosition))
    .comment("Where the filter is now, 0 at the heel to 1 at the toe, after the pedal's smoothing.");

const PRESETS: &[Preset] = &[
    Preset { name: "Vintage", id: "vintage", values: &[("voicing", 0.0)] },
    Preset { name: "Modern", id: "modern", values: &[("voicing", 1.0)] },
    Preset { name: "Cocked Wah", id: "cocked", values: &[("voicing", 0.0), ("pedal", 40.0), ("resonance", 5.0)] },
    Preset {
        name: "Wide Vocal",
        id: "wide-vocal",
        values: &[("voicing", 0.0), ("heel", 300.0), ("toe", 2800.0), ("resonance", 6.0)],
    },
    Preset {
        name: "Bass Wah",
        id: "bass",
        values: &[("voicing", 1.0), ("heel", 150.0), ("toe", 1200.0), ("resonance", 3.0)],
    },
];

/// OR Wah
pub static WAH: PluginInfo = PluginInfo {
    uri: "https://openrig.eu/plugins/wah",
    name: "OR Wah",
    description: "Expression-pedal wah in the manner of the classic inductor pedals: a resonant peak swept from about 350 Hz at the heel to 2.2 kHz at the toe, its Q and level changing along the way. Vintage and modern voicings, heel and toe frequencies, resonance. Map the Pedal control to an expression pedal.",
    class: Class::Filter,
    version: Version::parse("0.2.0"),
    license: "GPL-3.0-or-later",
    ports: &[
        Port::audio_in("in", "In"),
        Port::audio_out("out", "Out"),
        PEDAL,
        VOICING,
        HEEL,
        TOE,
        RESONANCE,
        OUTPUT,
        Port::enabled(),
        SWEEP,
    ],
    presets: PRESETS,
    view: Some(View::new(ViewKind::Sweep)),
    face: Face::basic(
        "Expression-pedal wah, vintage and modern",
        &["pedal", "voicing", "resonance", "heel", "toe", "output"],
    ),
    hard_rt: true,
};
