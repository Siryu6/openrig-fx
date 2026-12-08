//! Descriptions of OR Shimmer and OR Swell. Port indices and symbols are
//! frozen (see `ports-shimmer.lock` and `ports-swell.lock`).

use orx_dsp::Smoothing;
use orx_plugin::view::{View, ViewKind};
use orx_plugin::{Choice, Class, Face, Meter, Param, PluginInfo, Port, Preset, Role, Unit, Version};

/// Longest pre-delay, ms
pub const MAX_PREDELAY_MS: f32 = 250.0;
/// Shortest and longest mid decay (RT60), s
pub const MIN_DECAY_S: f32 = 0.5;
pub const MAX_DECAY_S: f32 = 30.0;
/// The end of the low cut's range that turns it off
pub const LOW_CUT_OFF: f32 = 20.0;
/// Shortest and longest swell, ms
pub const MIN_RISE_MS: f32 = 50.0;
pub const MAX_RISE_MS: f32 = 4000.0;

/// What the swell fades in, in choice order
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// The reverb only: the dry note keeps its attack
    Reverb = 0,
    /// The dry note too, like a volume pedal rolled up after each pick
    All = 1,
}

impl Target {
    pub(crate) fn from_value(v: i32) -> Self {
        if v == 1 { Target::All } else { Target::Reverb }
    }
}

/// In ascending order, the order hosts list scale points in
const INTERVALS: &[Choice] =
    &[Choice::new(-12.0, "Octave down"), Choice::new(7.0, "Fifth up"), Choice::new(12.0, "Octave up")];
const TARGETS: &[Choice] = &[Choice::new(0.0, "Reverb"), Choice::new(1.0, "All")];

const fn decay(default: f32, rank: u8) -> Port {
    Port::param(
        "decay",
        "Decay",
        Param::float(default, MIN_DECAY_S, MAX_DECAY_S)
            .unit(Unit::S)
            .log()
            .smooth(Smoothing::Multiplicative { ms: 100.0 })
            .role(Role::Decay)
            .primary(rank),
    )
    .comment("Time the reverb takes to fall by 60 dB at middle frequencies.")
}

const TONE: Param = Param::float(0.45, 0.1, 1.0).smooth(Smoothing::Multiplicative { ms: 100.0 }).role(Role::DecayHigh);
const TONE_COMMENT: &str =
    "Decay of the highs as a multiple of Decay: low is a dark, soft tail, 1 keeps the highs as long as the mids.";

const PREDELAY: Port = Port::param(
    "predelay",
    "Pre-delay",
    Param::float(30.0, 0.0, MAX_PREDELAY_MS).unit(Unit::Ms).role(Role::PreDelay),
)
.comment(
    "Gap between the dry note and the start of the reverb. A change crossfades to the new time, without a pitch bend.",
);
const MODULATION: Port = Port::param(
    "modulation",
    "Modulation",
    Param::float(40.0, 0.0, 100.0).unit(Unit::Percent).smooth(Smoothing::Linear { ms: 100.0 }),
)
.comment("Slow movement inside the reverb: keeps sustained notes from ringing, and turns lush when high.");
const LOW_CUT: Port = Port::param(
    "low_cut",
    "Low cut",
    Param::float(100.0, LOW_CUT_OFF, 1000.0).unit(Unit::Hz).log().smooth(Smoothing::Multiplicative { ms: 50.0 }),
)
.comment("High pass on the reverb only, so a long tail does not muddy the low end. Off at the minimum.");
const MIX: Port = Port::param(
    "mix",
    "Mix",
    Param::float(35.0, 0.0, 100.0).unit(Unit::Percent).smooth(Smoothing::Linear { ms: 20.0 }).role(Role::Mix).primary(3),
)
.comment("Up to 50 % the dry signal stays at unity and the reverb rises; above, the dry signal falls, to reverb only at 100 %.");

const SHIMMER_AMOUNT: Port = Port::param(
    "shimmer",
    "Shimmer",
    Param::float(50.0, 0.0, 100.0).unit(Unit::Percent).smooth(Smoothing::Linear { ms: 50.0 }).primary(2),
)
.comment("Share of the reverb shifted by the interval on every pass through its loop: the higher, the faster the tail climbs (or sinks) octave after octave. 0 % is a plain reverb.");
const INTERVAL: Port = Port::param("interval", "Interval", Param::choice(12.0, INTERVALS).unit(Unit::Semitones).role(Role::PitchShift))
    .comment("Pitch shift in the reverb's loop, semitones: an octave up (the classic shimmer), a fifth up, or an octave down. A change glides.");

const RISE: Port = Port::param(
    "rise",
    "Rise",
    Param::float(800.0, MIN_RISE_MS, MAX_RISE_MS)
        .unit(Unit::Ms)
        .log()
        .smooth(Smoothing::Multiplicative { ms: 50.0 })
        .role(Role::Attack)
        .primary(1),
)
.comment("Time the swell takes to rise from silence to full level after each note is picked.");
const SENSITIVITY: Port = Port::param(
    "sensitivity",
    "Sensitivity",
    Param::float(50.0, 0.0, 100.0).unit(Unit::Percent).primary(4),
)
.comment("How soft a note may be and still start a swell: higher catches lighter picking, lower ignores hum and string noise. A note must also stand 6 dB above what was ringing.");
const TARGET: Port = Port::param("swell", "Swell", Param::choice(0.0, TARGETS)).comment(
    "What swells in after each note: the reverb only (the dry note keeps its attack), or everything, dry note included, like a volume pedal rolled up.",
);
const SWELL_GAIN: Port = Port::meter("swell_gain", "Swell level", Meter::new(0.0, 1.0).role(Role::ModulationGain))
    .comment("Level the swell lets through now, 0 to 1.");

const VIEW: View = View::new(ViewKind::DecayCurve);

const SHIMMER_PRESETS: &[Preset] = &[
    Preset {
        name: "Heavenly",
        id: "heavenly",
        values: &[
            ("decay", 8.0),
            ("shimmer", 60.0),
            ("interval", 12.0),
            ("tone", 0.5),
            ("predelay", 40.0),
            ("modulation", 50.0),
            ("low_cut", 150.0),
            ("mix", 40.0),
        ],
    },
    Preset {
        name: "Sparkle",
        id: "sparkle",
        values: &[
            ("decay", 3.5),
            ("shimmer", 30.0),
            ("interval", 12.0),
            ("tone", 0.6),
            ("predelay", 20.0),
            ("mix", 25.0),
        ],
    },
    Preset {
        name: "Fifths Cathedral",
        id: "fifths",
        values: &[
            ("decay", 10.0),
            ("shimmer", 45.0),
            ("interval", 7.0),
            ("tone", 0.4),
            ("predelay", 60.0),
            ("modulation", 60.0),
            ("mix", 40.0),
        ],
    },
    Preset {
        name: "Deep Below",
        id: "deep-below",
        values: &[
            ("decay", 6.0),
            ("shimmer", 45.0),
            ("interval", -12.0),
            ("tone", 0.35),
            ("predelay", 30.0),
            ("low_cut", 60.0),
            ("mix", 35.0),
        ],
    },
    Preset {
        name: "Infinite Ascent",
        id: "ascent",
        values: &[
            ("decay", 14.0),
            ("shimmer", 85.0),
            ("interval", 12.0),
            ("tone", 0.55),
            ("predelay", 80.0),
            ("modulation", 70.0),
            ("low_cut", 200.0),
            ("mix", 50.0),
        ],
    },
];

const SWELL_PRESETS: &[Preset] = &[
    Preset {
        name: "Ambient Swell",
        id: "ambient-swell",
        values: &[("rise", 900.0), ("decay", 6.0), ("swell", 0.0), ("predelay", 40.0), ("mix", 45.0)],
    },
    Preset {
        name: "Slow Gear Pad",
        id: "slow-gear",
        values: &[("rise", 600.0), ("decay", 4.0), ("swell", 1.0), ("tone", 0.5), ("mix", 35.0)],
    },
    Preset {
        name: "Bowed",
        id: "bowed",
        values: &[("rise", 250.0), ("decay", 2.5), ("swell", 1.0), ("tone", 0.6), ("predelay", 15.0), ("mix", 25.0)],
    },
    Preset {
        name: "Endless Pad",
        id: "endless-pad",
        values: &[
            ("rise", 2000.0),
            ("decay", 12.0),
            ("swell", 0.0),
            ("modulation", 65.0),
            ("low_cut", 180.0),
            ("predelay", 60.0),
            ("mix", 55.0),
        ],
    },
];

/// OR Shimmer
pub static SHIMMER: PluginInfo = PluginInfo {
    uri: "https://openrig.eu/plugins/shimmer",
    name: "OR Shimmer",
    description: "Shimmer reverb: a lush, modulated hall whose loop shifts part of the tail an octave up (or a fifth up, or an octave down) on every pass, so the notes rise into a choir of octaves as they fade. Decay in seconds, shimmer amount, tone, pre-delay, low cut, and a tail that rings out when bypassed.",
    class: Class::Reverb,
    version: Version::parse("0.2.1"),
    license: "GPL-3.0-or-later",
    ports: &[
        Port::audio_in("in_l", "In L"),
        Port::audio_in("in_r", "In R"),
        Port::audio_out("out_l", "Out L"),
        Port::audio_out("out_r", "Out R"),
        decay(8.0, 1),
        SHIMMER_AMOUNT,
        INTERVAL,
        Port::param("tone", "Tone", TONE.primary(4)).comment(TONE_COMMENT),
        PREDELAY,
        MODULATION,
        LOW_CUT,
        MIX,
        Port::enabled(),
    ],
    presets: SHIMMER_PRESETS,
    view: Some(VIEW),
    face: Face::basic(
        "Reverb rising in octaves",
        &["decay", "shimmer", "mix", "tone", "interval", "predelay", "modulation", "low_cut"],
    ),
    hard_rt: true,
};

/// OR Swell
pub static SWELL: PluginInfo = PluginInfo {
    uri: "https://openrig.eu/plugins/swell",
    name: "OR Swell",
    description: "Swell reverb: after each picked note the reverb fades in slowly, without the attack, into an ambient pad; optionally the dry note swells too, like a volume pedal rolled up. Rise time, sensitivity, decay in seconds, tone, pre-delay, low cut, and a tail that rings out when bypassed.",
    class: Class::Reverb,
    version: Version::parse("0.2.1"),
    license: "GPL-3.0-or-later",
    ports: &[
        Port::audio_in("in_l", "In L"),
        Port::audio_in("in_r", "In R"),
        Port::audio_out("out_l", "Out L"),
        Port::audio_out("out_r", "Out R"),
        RISE,
        decay(6.0, 2),
        SENSITIVITY,
        TARGET,
        Port::param("tone", "Tone", TONE).comment(TONE_COMMENT),
        PREDELAY,
        MODULATION,
        LOW_CUT,
        MIX,
        Port::enabled(),
        SWELL_GAIN,
    ],
    presets: SWELL_PRESETS,
    view: Some(VIEW),
    face: Face::basic(
        "Reverb that swells in after each note",
        &["rise", "decay", "mix", "sensitivity", "swell", "tone", "predelay", "modulation", "low_cut"],
    ),
    hard_rt: true,
};
