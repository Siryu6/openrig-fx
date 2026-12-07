//! The rotary speaker processor.

use crate::info::{CYCLE, ROTARY};
use orx_dsp::adaa::{Adaa1, Tanh};
use orx_dsp::delay::DelayLine;
use orx_dsp::filter::Shape;
use orx_dsp::filter::allpass::warp;
use orx_dsp::filter::crossover::Crossover;
use orx_dsp::filter::onepole::{DcBlocker, OnePole};
use orx_dsp::filter::svf::{Svf, SvfCoeffs};
use orx_dsp::math::{cos_turns, db_to_gain, sin_turns};
use orx_dsp::modulation::Rotor;
use orx_dsp::oversample::{HalfbandDesign, Stage2x};
use orx_dsp::{Smoother, Smoothing};
use orx_plugin::{Config, Context, Param, Plugin, PluginInfo, PortKind};

/// Speed of sound, m/s
pub(crate) const SOUND: f32 = 343.0;
/// Radius of the horn's mouth and of the drum's opening around their
/// axes, metres (the 122's horn, 19.2 cm; its drum, 22 cm)
pub(crate) const HORN_RADIUS: f32 = 0.192;
pub(crate) const DRUM_RADIUS: f32 = 0.22;
/// Microphone distance from the rotors' axis at 0 % and 100 %, metres
pub(crate) const MIC_NEAR: f32 = 0.45;
pub(crate) const MIC_FAR: f32 = 1.8;
/// Back wall behind the rotors' axis and side walls on both sides,
/// metres, with the share of sound each reflects at full Cabinet
pub(crate) const BACK_WALL: f32 = 0.24;
pub(crate) const SIDE_WALL: f32 = 0.36;
const BACK_REFLECTION: f32 = 0.5;
const SIDE_REFLECTION: f32 = 0.35;
/// Crossover of the 122 (800 Hz), the horn driver's top and the drum's
/// bottom
const CROSSOVER: f64 = 800.0;
const HORN_TOP: f64 = 6_800.0;
const DRUM_BOTTOM: f64 = 40.0;
/// Corner of the horn's treble pointing away from and at a microphone
const BEAM_DULL: f64 = 2_500.0;
const BEAM_BRIGHT: f64 = 16_000.0;
/// Horn level pointing away from a microphone (its beam's floor), and
/// the drum's
const HORN_FLOOR: f32 = 0.2;
const DRUM_FLOOR: f32 = 0.3;
/// Drum turns per horn turn at the slow and the fast speed (the 122:
/// 40 rpm against 48, 342 against 400)
pub(crate) const DRUM_SLOW_RATIO: f64 = 40.0 / 48.0;
pub(crate) const DRUM_FAST_RATIO: f64 = 342.0 / 400.0;
/// Time constants of the rotors at 100 % inertia, seconds (see the
/// crate documentation for their sources)
pub(crate) const HORN_UP: f64 = 0.22;
pub(crate) const HORN_DOWN: f64 = 0.33;
pub(crate) const DRUM_UP: f64 = 2.7;
pub(crate) const DRUM_DOWN: f64 = 1.5;
/// Slowest change of speed near the target, Hz per second (the belts'
/// friction: a braked rotor comes to rest)
const FLOOR: f64 = 0.1;
/// Drive: gain range, tube bias (asymmetry), and the level kept at unity
const DRIVE_LOW_DB: f32 = -6.0;
const DRIVE_RANGE_DB: f32 = 36.0;
const BIAS: f32 = 0.25;
const UNITY: f32 = 0.2;
/// Size of the rotors' mouths, metres: up close, a microphone hears a
/// mouth's whole width, so the level rises less than with a point
const MOUTH: f32 = 0.15;
/// Points of the level tables, over the mic distance from 0 to 100 %
const LEVELS: usize = 21;
/// Angles averaged over a turn for the level tables
const TURN: usize = 256;
/// Delay of the nearest path, samples: room for the Hermite reader
const MIN_DELAY: f32 = 2.0;
/// Angle of both rotors at rest, turns
const START_ANGLE: f64 = 0.2;
/// Paths of each microphone: the direct sound and three reflections
const PATHS: usize = 4;

/// A point or a direction in the plane, metres (x toward the front)
type Vec2 = [f32; 2];

/// One sound path: where it seems to come from, the way its source
/// faces, and the share of it the walls send back (1 for the direct one)
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Image {
    pub pos: Vec2,
    pub axis: Vec2,
    pub reflection: f32,
}

/// The direct sound of a source at `pos` facing `axis` and its mirror
/// images in the back wall and the two side walls
#[inline]
pub(crate) fn images(pos: Vec2, axis: Vec2) -> [Image; PATHS] {
    let [x, y] = pos;
    let [ax, ay] = axis;
    [
        Image { pos, axis, reflection: 1.0 },
        Image { pos: [-2.0 * BACK_WALL - x, y], axis: [-ax, ay], reflection: BACK_REFLECTION },
        Image { pos: [x, 2.0 * SIDE_WALL - y], axis: [ax, -ay], reflection: SIDE_REFLECTION },
        Image { pos: [x, -2.0 * SIDE_WALL - y], axis: [ax, -ay], reflection: SIDE_REFLECTION },
    ]
}

/// Distance from `image` to `mic`, metres, and how much the source faces
/// it: 1 pointing at it, 0 pointing away ((1 + cos α) / 2)
#[inline]
pub(crate) fn path(image: &Image, mic: Vec2) -> (f32, f32) {
    let dx = mic[0] - image.pos[0];
    let dy = mic[1] - image.pos[1];
    let d = (dx * dx + dy * dy).sqrt().max(1e-3);
    let facing = 0.5 + 0.5 * (image.axis[0] * dx + image.axis[1] * dy) / d;
    (d, facing)
}

/// Level of a path `dist` metres long from a source facing the
/// microphone by `facing` (see [`path`]): the beam, from its floor
/// pointing away to one pointing at it, over the distance. The horn's
/// beam narrows as the square of `facing`, the drum's does not
#[inline]
pub(crate) fn horn_gain(dist: f32, facing: f32) -> f32 {
    (HORN_FLOOR + (1.0 - HORN_FLOOR) * facing * facing) / (dist * dist + MOUTH * MOUTH).sqrt()
}

#[inline]
pub(crate) fn drum_gain(dist: f32, facing: f32) -> f32 {
    (DRUM_FLOOR + (1.0 - DRUM_FLOOR) * facing) / (dist * dist + MOUTH * MOUTH).sqrt()
}

/// Mean square over a turn of the direct path and of the reflections of
/// a source `radius` from the axis heard by a microphone at `mic`, the
/// first `paths` paths
pub(crate) fn turn_power(radius: f32, mic: Vec2, paths: usize, gain: fn(f32, f32) -> f32) -> (f32, f32) {
    let (mut direct, mut walls) = (0.0f64, 0.0f64);
    for k in 0..TURN {
        let a = k as f32 / TURN as f32;
        let axis = [cos_turns(a), sin_turns(a)];
        for (n, image) in images([radius * axis[0], radius * axis[1]], axis).iter().enumerate().take(paths) {
            let (dist, facing) = path(image, mic);
            let g = f64::from(image.reflection * gain(dist, facing));
            if n == 0 { direct += g * g } else { walls += g * g }
        }
    }
    ((direct / TURN as f64) as f32, (walls / TURN as f64) as f32)
}

/// Mean squares of the direct sound and of the reflections over a turn,
/// against the mic distance (horn microphones taken at 45°, between the
/// usual spreads: the side walls make the only difference)
struct Levels {
    horn: [(f32, f32); LEVELS],
    drum: [(f32, f32); LEVELS],
}

impl Levels {
    fn new() -> Self {
        let mut l = Self { horn: [(1.0, 0.0); LEVELS], drum: [(1.0, 0.0); LEVELS] };
        for k in 0..LEVELS {
            let d = mic_distance(100.0 * k as f32 / (LEVELS - 1) as f32);
            let side = d * core::f32::consts::FRAC_1_SQRT_2;
            l.horn[k] = turn_power(HORN_RADIUS, [side, side], PATHS, horn_gain);
            l.drum[k] = turn_power(DRUM_RADIUS, [d, 0.0], 2, drum_gain);
        }
        l
    }

    /// Gains bringing the horn and the drum to a mean square of one at
    /// `distance` percent and reflections `cab` (0 to 1)
    #[inline]
    fn norms(&self, distance: f32, cab: f32) -> (f32, f32) {
        let x = (distance * 0.01).clamp(0.0, 1.0) * (LEVELS - 1) as f32;
        let i = (x as usize).min(LEVELS - 2);
        let t = x - i as f32;
        let at = |table: &[(f32, f32); LEVELS]| {
            let (a, b) = (table[i], table[i + 1]);
            let direct = a.0 + (b.0 - a.0) * t;
            let walls = a.1 + (b.1 - a.1) * t;
            1.0 / (direct + cab * cab * walls).max(1e-6).sqrt()
        };
        (at(&self.horn), at(&self.drum))
    }
}

/// Microphone distance from the axis at `distance` percent, metres
#[inline]
pub(crate) fn mic_distance(distance: f32) -> f32 {
    let t = (distance * 0.01).clamp(0.0, 1.0);
    MIC_NEAR + (MIC_FAR - MIC_NEAR) * t * t
}

/// The level of the drive, the breakup at 2x the sample rate
struct Drive {
    stage: Stage2x,
    shaper: Adaa1,
    /// Previous input at the high rate, for the clean path's half sample
    prev: f32,
    dc: DcBlocker,
    /// Drive the gains below were worked out for (they change only while
    /// the knob moves)
    amount: f32,
    gain: f32,
    comp: f32,
}

impl Drive {
    fn new(sample_rate: f64) -> Self {
        let mut d = Self {
            stage: Stage2x::new(&HalfbandDesign::steep()),
            shaper: Adaa1::default(),
            prev: 0.0,
            dc: DcBlocker::new(sample_rate, 10.0),
            amount: f32::NAN,
            gain: 1.0,
            comp: 1.0,
        };
        d.set_amount(0.0);
        d
    }

    /// The shaper's gain at drive `d` in [0, 1], and the make-up gain
    /// keeping its level at `UNITY` at one
    fn set_amount(&mut self, d: f32) {
        self.amount = d;
        self.gain = db_to_gain(DRIVE_LOW_DB + DRIVE_RANGE_DB * d);
        self.comp = UNITY / ((self.gain * UNITY + BIAS).tanh() - BIAS.tanh());
    }

    fn reset(&mut self) {
        self.stage.reset();
        self.shaper.reset();
        self.prev = 0.0;
        self.dc.reset();
    }

    /// One sample at drive `d` in [0, 1]: a tanh biased off its centre,
    /// its small-signal gain and its level at `UNITY` kept at one, blended
    /// in over the first tenth of the range
    #[inline]
    fn process(&mut self, x: f32, d: f32) -> f32 {
        if d != self.amount {
            self.set_amount(d);
        }
        let (gain, comp) = (self.gain, self.comp);
        let blend = (10.0 * d).min(1.0);
        let rest = BIAS.tanh();
        let up = self.stage.upsample(x);
        let mut half = [0.0; 2];
        for (h, u) in half.iter_mut().zip(up) {
            // The ADAA output is half a sample late: so is the clean one
            let clean = 0.5 * (u + self.prev);
            self.prev = u;
            *h = if blend > 0.0 {
                let shaped = comp * (self.shaper.process(&Tanh, gain * u + BIAS) - rest);
                clean + blend * (shaped - clean)
            } else {
                self.shaper.prime(&Tanh, gain * u + BIAS);
                clean
            };
        }
        self.dc.process(self.stage.downsample(half))
    }
}

/// Port indices
#[derive(Debug, Clone, Copy)]
struct Ix {
    fast: usize,
    brake: usize,
    drive: usize,
    balance: usize,
    spread: usize,
    distance: usize,
    cabinet: usize,
    slow_rate: usize,
    fast_rate: usize,
    inertia: usize,
    output: usize,
    phase: usize,
    horn_speed: usize,
    drum_speed: usize,
    cycle: usize,
}

impl Ix {
    fn of(info: &PluginInfo) -> Self {
        let i = |s: &str| info.port_index(s).unwrap_or(usize::MAX);
        Self {
            fast: i("fast"),
            brake: i("brake"),
            drive: i("drive"),
            balance: i("balance"),
            spread: i("spread"),
            distance: i("distance"),
            cabinet: i("cabinet"),
            slow_rate: i("slow_rate"),
            fast_rate: i("fast_rate"),
            inertia: i("inertia"),
            output: i("output"),
            phase: i("lfo_phase"),
            horn_speed: i("horn_speed"),
            drum_speed: i("drum_speed"),
            cycle: i("cycle"),
        }
    }
}

fn param(info: &PluginInfo, index: usize) -> Param {
    match info.ports.get(index).map(|p| p.kind) {
        Some(PortKind::Param(p)) => p,
        _ => Param::float(0.0, 0.0, 1.0),
    }
}

/// Target speeds of the horn and the drum, Hz
pub(crate) fn targets(fast: bool, brake: bool, slow_hz: f64, fast_hz: f64) -> (f64, f64) {
    if brake {
        (0.0, 0.0)
    } else if fast {
        (fast_hz, fast_hz * DRUM_FAST_RATIO)
    } else {
        (slow_hz, slow_hz * DRUM_SLOW_RATIO)
    }
}

/// OR Rotary
pub struct Rotary {
    ix: Ix,
    sample_rate: f64,
    drive: Drive,
    crossover: Crossover,
    horn_top: Svf,
    drum_bottom: Svf,
    horn_line: DelayLine,
    drum_line: DelayLine,
    horn: Rotor,
    drum: Rotor,
    /// Treble of each horn path at each microphone
    beams: [[OnePole; PATHS]; 2],
    /// Warped corners of the beam pointing away and at a microphone
    dull: f32,
    bright: f32,
    inertia: f32,
    drive_amount: Smoother,
    horn_gain: Smoother,
    drum_gain: Smoother,
    spread: Smoother,
    distance: Smoother,
    cabinet: Smoother,
    output: Smoother,
    cycle: [[f32; CYCLE]; 2],
    levels: Levels,
    /// Smoothers and rotors snap to the parameters on the next block
    fresh: bool,
}

impl Rotary {
    fn set_inertia(&mut self, percent: f32) {
        let k = f64::from(percent.clamp(25.0, 400.0)) * 0.01;
        self.horn.set_inertia(HORN_UP * k, HORN_DOWN * k);
        self.drum.set_inertia(DRUM_UP * k, DRUM_DOWN * k);
        self.inertia = percent;
    }
}

impl Plugin for Rotary {
    const INFO: &'static PluginInfo = &ROTARY;

    fn new(config: &Config) -> Self {
        let info = Self::INFO;
        let ix = Ix::of(info);
        let sr = config.sample_rate;
        let smoother = |i: usize| {
            let p = param(info, i);
            Smoother::new(p.smoothing, sr as f32, p.default)
        };
        let gains = Smoothing::Linear { ms: 30.0 };
        // Longest path: the farthest microphone, a mouth across the axis
        // and a wall's detour
        let longest = MIC_FAR + DRUM_RADIUS + 2.0 * BACK_WALL + 2.0 * SIDE_WALL;
        let line = (f64::from(longest / SOUND) * sr).ceil() as usize + 8;
        let mut horn = Rotor::new(sr, HORN_UP, HORN_DOWN);
        let mut drum = Rotor::new(sr, DRUM_UP, DRUM_DOWN);
        horn.set_floor(FLOOR);
        drum.set_floor(FLOOR);
        let mut r = Self {
            ix,
            sample_rate: sr,
            drive: Drive::new(sr),
            crossover: Crossover::new(sr, CROSSOVER),
            horn_top: Svf::new(SvfCoeffs::lowpass(sr, HORN_TOP)),
            drum_bottom: Svf::new(SvfCoeffs::new(
                Shape::Highpass,
                sr,
                DRUM_BOTTOM,
                core::f64::consts::FRAC_1_SQRT_2,
                0.0,
            )),
            horn_line: DelayLine::new(line),
            drum_line: DelayLine::new(line),
            horn,
            drum,
            beams: [[OnePole::default(); PATHS]; 2],
            dull: warp((BEAM_DULL / sr) as f32),
            bright: warp((BEAM_BRIGHT / sr) as f32),
            inertia: 100.0,
            drive_amount: smoother(ix.drive),
            horn_gain: Smoother::new(gains, sr as f32, 1.0),
            drum_gain: Smoother::new(gains, sr as f32, 1.0),
            spread: smoother(ix.spread),
            distance: smoother(ix.distance),
            cabinet: smoother(ix.cabinet),
            output: Smoother::new(Smoothing::Linear { ms: 20.0 }, sr as f32, 1.0),
            cycle: [[0.0; CYCLE]; 2],
            levels: Levels::new(),
            fresh: true,
        };
        r.reset();
        r
    }

    fn reset(&mut self) {
        self.drive.reset();
        self.crossover.reset();
        self.horn_top.reset();
        self.drum_bottom.reset();
        self.horn_line.reset();
        self.drum_line.reset();
        // Both rotors start turned 72° away from the front, where they
        // are about at their mean level over a turn: a cabinet loaded with
        // the brake on is neither at its loudest nor at its dullest
        self.horn.set_angle(START_ANGLE);
        self.drum.set_angle(START_ANGLE);
        self.beams.iter_mut().flatten().for_each(OnePole::reset);
        self.cycle = [[0.0; CYCLE]; 2];
        self.fresh = true;
    }

    fn process(&mut self, ctx: &mut Context<'_>) {
        let ix = self.ix;
        let p = &ctx.params;
        let (horn_target, drum_target) = targets(
            p.get(ix.fast) > 0.5,
            p.get(ix.brake) > 0.5,
            f64::from(p.get(ix.slow_rate)),
            f64::from(p.get(ix.fast_rate)),
        );
        let inertia = p.get(ix.inertia);
        if inertia != self.inertia {
            self.set_inertia(inertia);
        }
        let balance = p.get(ix.balance);
        let targets = [
            p.get(ix.drive) * 0.01,
            db_to_gain(0.5 * balance),
            db_to_gain(-0.5 * balance),
            p.get(ix.spread),
            p.get(ix.distance),
            p.get(ix.cabinet) * 0.01,
            db_to_gain(p.get(ix.output)),
        ];
        let smoothers = [
            &mut self.drive_amount,
            &mut self.horn_gain,
            &mut self.drum_gain,
            &mut self.spread,
            &mut self.distance,
            &mut self.cabinet,
            &mut self.output,
        ];
        if self.fresh {
            for (s, t) in smoothers.into_iter().zip(targets) {
                s.reset(t);
            }
            self.horn.settle(horn_target);
            self.drum.settle(drum_target);
            self.fresh = false;
        } else {
            for (s, t) in smoothers.into_iter().zip(targets) {
                s.set_target(t);
            }
        }

        let per_metre = self.sample_rate as f32 / SOUND;
        let (dull, bright) = (self.dull, self.bright);
        for i in 0..ctx.frames {
            let x = ctx.inputs.first().map_or(0.0, |s| s[i]);
            let x = self.drive.process(x, self.drive_amount.next());
            let (low, high) = self.crossover.process(x);
            self.horn_line.write(self.horn_top.process(high));
            self.drum_line.write(self.drum_bottom.process(low));

            let half_spread = self.spread.next() * (0.5 / 360.0);
            let distance = self.distance.next();
            let d = mic_distance(distance);
            let cab = self.cabinet.next();
            let (horn_norm, drum_norm) = self.levels.norms(distance, cab);
            let mic_x = d * cos_turns(half_spread);
            let mic_y = d * sin_turns(half_spread);
            let mics = [[mic_x, mic_y], [mic_x, -mic_y]];
            // Delays are counted from the nearest a path can be
            let base = d - DRUM_RADIUS;
            let paths = if cab > 0.0 { PATHS } else { 1 };

            // The horn turns counterclockwise seen from above, the drum
            // clockwise
            let horn_angle = self.horn.next(horn_target) as f32;
            let axis = [cos_turns(horn_angle), sin_turns(horn_angle)];
            let horn_images = images([HORN_RADIUS * axis[0], HORN_RADIUS * axis[1]], axis);
            let mut horn = [0.0f32; 2];
            for (c, mic) in mics.iter().enumerate() {
                for (k, image) in horn_images.iter().enumerate().take(paths) {
                    let (dist, facing) = path(image, *mic);
                    let f2 = facing * facing;
                    let weight = image.reflection * horn_gain(dist, facing);
                    let weight = if k == 0 { weight } else { weight * cab };
                    let y = self.horn_line.read_hermite((dist - base) * per_metre + MIN_DELAY);
                    let beam = &mut self.beams[c][k];
                    beam.set_warped(dull + (bright - dull) * f2);
                    horn[c] += weight * beam.lowpass(y);
                    if k == 0 {
                        // Relative to the horn pointing at the microphone
                        let bin = ((horn_angle * CYCLE as f32) as usize).min(CYCLE - 1);
                        self.cycle[c][bin] = HORN_FLOOR + (1.0 - HORN_FLOOR) * f2;
                    }
                }
            }

            let drum_angle = 1.0 - self.drum.next(drum_target) as f32;
            let drum_axis = [cos_turns(drum_angle), sin_turns(drum_angle)];
            let drum_images = images([DRUM_RADIUS * drum_axis[0], DRUM_RADIUS * drum_axis[1]], drum_axis);
            let drum_mic = [d, 0.0];
            let mut drum = 0.0;
            for (k, image) in drum_images.iter().enumerate().take(paths.min(2)) {
                let (dist, facing) = path(image, drum_mic);
                let weight = image.reflection * drum_gain(dist, facing);
                let weight = if k == 0 { weight } else { weight * cab };
                drum += weight * self.drum_line.read_hermite((dist - base) * per_metre + MIN_DELAY);
            }

            let hg = self.horn_gain.next() * horn_norm;
            let dg = self.drum_gain.next() * drum_norm * drum;
            let out = self.output.next();
            for (c, h) in horn.iter().enumerate() {
                if let Some(o) = ctx.outputs.get_mut(c) {
                    o[i] = (hg * h + dg) * out;
                }
            }
        }

        let angle = self.horn.angle() as f32;
        ctx.meters.set(ix.phase, angle);
        ctx.meters.set(ix.horn_speed, self.horn.speed() as f32);
        ctx.meters.set(ix.drum_speed, self.drum.speed() as f32);
        if ctx.streams.due(ix.cycle) {
            let mut values = [0.0f32; CYCLE * 2];
            for (c, row) in self.cycle.iter().enumerate() {
                values[c * CYCLE..(c + 1) * CYCLE].copy_from_slice(row);
            }
            ctx.streams.send(ix.cycle, (ctx.frames.max(1) - 1) as u32, angle, &values);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn images_mirror_the_source_in_the_walls() {
        let im = images([0.1, 0.05], [0.6, 0.8]);
        assert_eq!(im[0].pos, [0.1, 0.05]);
        assert_eq!(im[1].pos, [-2.0 * BACK_WALL - 0.1, 0.05]);
        assert_eq!(im[1].axis, [-0.6, 0.8]);
        assert_eq!(im[2].pos, [0.1, 2.0 * SIDE_WALL - 0.05]);
        assert_eq!(im[3].pos, [0.1, -2.0 * SIDE_WALL - 0.05]);
        assert_eq!(im[2].axis, [0.6, -0.8]);
        // A mirror image is as far from a point on the wall as the source
        let wall = [-BACK_WALL, 0.3];
        let (a, _) = path(&im[0], wall);
        let (b, _) = path(&im[1], wall);
        assert!((a - b).abs() < 1e-6);
    }

    #[test]
    fn facing_is_one_at_the_mic_and_zero_away() {
        let mic = [1.0, 0.0];
        let at = Image { pos: [0.2, 0.0], axis: [1.0, 0.0], reflection: 1.0 };
        let away = Image { axis: [-1.0, 0.0], ..at };
        let side = Image { axis: [0.0, 1.0], ..at };
        assert!((path(&at, mic).1 - 1.0).abs() < 1e-6);
        assert!(path(&away, mic).1.abs() < 1e-6);
        assert!((path(&side, mic).1 - 0.5).abs() < 1e-6);
        assert!((path(&at, mic).0 - 0.8).abs() < 1e-6);
    }

    #[test]
    fn drive_is_unity_for_small_signals_and_at_its_unity_level() {
        for d in [0.1f32, 0.5, 1.0] {
            let gain = db_to_gain(DRIVE_LOW_DB + DRIVE_RANGE_DB * d);
            let rest = BIAS.tanh();
            let comp = UNITY / ((gain * UNITY + BIAS).tanh() - rest);
            let f = |u: f32| comp * ((gain * u + BIAS).tanh() - rest);
            assert!((f(UNITY) - UNITY).abs() < 1e-5, "drive {d}");
            if d < 0.2 {
                let slope = (f(1e-3) - f(-1e-3)) / 2e-3;
                assert!((slope - 1.0).abs() < 0.2, "drive {d}: slope {slope}");
            }
        }
    }
}
