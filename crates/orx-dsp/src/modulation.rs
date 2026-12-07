//! Pieces of modulation effects that are not oscillators (see
//! [`crate::lfo`]) or filters (see [`crate::filter`]).
//!
//! [`Lag`] is a one-pole follower with separate rise and fall times: the
//! light of a lamp that heats faster than it cools, a photocell that
//! reacts faster to light than to darkness. Driven by an LFO it skews
//! the waveform the way an opto circuit does.
//!
//! [`Lamp`] chains two of them into an incandescent lamp lighting a
//! photocell, the sweep of the vibe pedals: the filament heats faster
//! than it cools, its light grows steeply with its heat, and the cell's
//! conductance follows the light quickly and lets go of it slowly.
//!
//! [`Rotor`] is a spinning mass driven toward a target speed: the horn and
//! the drum of a rotary speaker, which take their time to speed up and to
//! slow down, each at its own pace.

/// Coefficient of a one-pole follower `y += a·(x − y)` reaching 1 − 1/e
/// of a step after `ms`
#[inline]
pub fn pole(ms: f64, sample_rate: f64) -> f32 {
    (1.0 - (-1000.0 / (ms * sample_rate)).exp()) as f32
}

/// One-pole follower with separate rise and fall times
#[derive(Debug, Clone, Copy)]
pub struct Lag {
    rise: f32,
    fall: f32,
    value: f32,
}

impl Lag {
    /// A follower at `value`, rising toward a higher target in about
    /// `rise_ms` and falling in about `fall_ms`
    pub fn new(rise_ms: f64, fall_ms: f64, sample_rate: f64, value: f32) -> Self {
        Self { rise: pole(rise_ms, sample_rate), fall: pole(fall_ms, sample_rate), value }
    }

    /// Jump to `value`
    pub fn reset(&mut self, value: f32) {
        self.value = value;
    }

    #[inline]
    pub fn value(&self) -> f32 {
        self.value
    }

    /// Move toward `target` by one sample, and return the new value
    #[inline]
    pub fn process(&mut self, target: f32) -> f32 {
        let a = if target > self.value { self.rise } else { self.fall };
        self.value += a * (target - self.value);
        self.value
    }
}

/// Filament: heats in about 8 ms, cools in about 25 ms
const FILAMENT_HEAT_MS: f64 = 8.0;
const FILAMENT_COOL_MS: f64 = 25.0;
/// Photocell: conductance up in about 6 ms, down in about 60 ms
const CELL_ON_MS: f64 = 6.0;
const CELL_OFF_MS: f64 = 60.0;
/// Conductance of a cadmium sulphide cell against light: `light^γ`
const CELL_GAMMA: f32 = 0.8;

/// An incandescent lamp lighting a photocell (LDR).
///
/// Driven by a current in [0, 1], the filament's heat follows the power
/// (current²) through a [`Lag`]; the light grows as heat², so the lamp
/// stays dim for most of a sine's cycle and flashes at its top; the
/// cell's conductance, `light^0.8` in [0, 1], follows through a second
/// [`Lag`], up in about 6 ms, down in about 60 ms. The sweep is therefore
/// lopsided (a fast rise, a slow fall) and shrinks as the drive speeds
/// up, the way the lamp-and-cell vibes behave.
#[derive(Debug, Clone, Copy)]
pub struct Lamp {
    filament: Lag,
    cell: Lag,
}

impl Lamp {
    /// A lamp at rest under a steady `current`
    pub fn new(sample_rate: f64, current: f32) -> Self {
        let mut lamp = Self {
            filament: Lag::new(FILAMENT_HEAT_MS, FILAMENT_COOL_MS, sample_rate, 0.0),
            cell: Lag::new(CELL_ON_MS, CELL_OFF_MS, sample_rate, 0.0),
        };
        lamp.settle(current);
        lamp
    }

    /// Conductance the cell settles to under a steady `current`
    pub fn steady(current: f32) -> f32 {
        let heat = Self::power(current);
        (heat * heat).powf(CELL_GAMMA)
    }

    /// Jump to the rest state of a steady `current`
    pub fn settle(&mut self, current: f32) {
        self.filament.reset(Self::power(current));
        self.cell.reset(Self::steady(current));
    }

    /// Conductance now, in [0, 1]
    #[inline]
    pub fn conductance(&self) -> f32 {
        self.cell.value()
    }

    /// One sample at `current`: the cell's new conductance, in [0, 1]
    #[inline]
    pub fn process(&mut self, current: f32) -> f32 {
        let heat = self.filament.process(Self::power(current));
        self.cell.process((heat * heat).powf(CELL_GAMMA))
    }

    #[inline]
    fn power(current: f32) -> f32 {
        let c = current.clamp(0.0, 1.0);
        c * c
    }
}

/// A rotor spun by a motor toward a target speed, with inertia.
///
/// The speed follows the target as a first-order system, as the rotors of
/// rotary speakers are measured to (Herrera, Hanson and Abel, "Discrete
/// time emulation of the Leslie speaker", AES 127th Convention, 2009): an
/// exponential approach with one time constant while speeding up and
/// another while slowing down. A speed change of `Δ` is 63 % done after
/// the time constant and 95 % after three. Near a standstill a small
/// constant deceleration takes over from the exponential tail, so a
/// braked rotor comes to rest instead of creeping forever. The angle is
/// kept in `f64` turns.
#[derive(Debug, Clone, Copy)]
pub struct Rotor {
    /// Speed, turns per sample
    speed: f64,
    /// Angle, turns in [0, 1)
    angle: f64,
    /// Per-sample coefficients of the approach while speeding up and down
    up: f64,
    down: f64,
    /// Smallest speed change per sample (turns per sample²)
    floor: f64,
    sample_rate: f64,
}

impl Rotor {
    /// A rotor at rest, speeding up in `up_s` and slowing down in `down_s`
    /// (time constants, seconds), with no floor deceleration
    pub fn new(sample_rate: f64, up_s: f64, down_s: f64) -> Self {
        let mut r = Self { speed: 0.0, angle: 0.0, up: 1.0, down: 1.0, floor: 0.0, sample_rate };
        r.set_inertia(up_s, down_s);
        r
    }

    /// Time constants while speeding up and slowing down, seconds
    pub fn set_inertia(&mut self, up_s: f64, down_s: f64) {
        let coef = |t: f64| if t.is_finite() && t > 0.0 { 1.0 - (-1.0 / (t * self.sample_rate)).exp() } else { 1.0 };
        self.up = coef(up_s);
        self.down = coef(down_s);
    }

    /// Deceleration that takes over near the target, Hz per second: the
    /// speed changes by at least this much per second until it is there
    pub fn set_floor(&mut self, hz_per_s: f64) {
        let f = if hz_per_s.is_finite() { hz_per_s.max(0.0) } else { 0.0 };
        self.floor = f / (self.sample_rate * self.sample_rate);
    }

    /// Spin at `hz` from now on, without a ramp
    pub fn settle(&mut self, hz: f64) {
        self.speed = Self::per_sample(hz, self.sample_rate);
    }

    /// Jump to `angle` turns
    pub fn set_angle(&mut self, angle: f64) {
        self.angle = if angle.is_finite() { angle.rem_euclid(1.0) } else { 0.0 };
    }

    /// Speed now, Hz
    #[inline]
    pub fn speed(&self) -> f64 {
        self.speed * self.sample_rate
    }

    /// Angle now, turns in [0, 1)
    #[inline]
    pub fn angle(&self) -> f64 {
        self.angle
    }

    /// The angle now, then one sample of spinning toward `target_hz`
    #[inline]
    pub fn next(&mut self, target_hz: f64) -> f64 {
        let angle = self.angle;
        let target = Self::per_sample(target_hz, self.sample_rate);
        let diff = target - self.speed;
        let coef = if target > self.speed { self.up } else { self.down };
        let step = diff * coef;
        self.speed += if step.abs() >= self.floor { step } else { diff.clamp(-self.floor, self.floor) };
        self.angle += self.speed;
        if self.angle >= 1.0 {
            self.angle -= 1.0;
        }
        angle
    }

    #[inline]
    fn per_sample(hz: f64, sample_rate: f64) -> f64 {
        if hz.is_finite() && sample_rate > 0.0 { (hz / sample_rate).clamp(0.0, 0.25) } else { 0.0 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f64 = 48_000.0;

    #[test]
    fn rotor_reaches_63_percent_after_its_time_constants() {
        for (up, down) in [(0.2, 0.35), (2.5, 1.5)] {
            let mut r = Rotor::new(SR, up, down);
            r.settle(1.0);
            // Speeding up from 1 to 7 Hz: 1 + 6·(1 − 1/e) after `up`
            let n = (up * SR) as usize;
            for _ in 0..n {
                r.next(7.0);
            }
            let want = 1.0 + 6.0 * (1.0 - (-1.0f64).exp());
            assert!((r.speed() - want).abs() < 2e-3, "up {up}: {} Hz, want {want}", r.speed());
            r.settle(7.0);
            for _ in 0..(down * SR) as usize {
                r.next(1.0);
            }
            let want = 1.0 + 6.0 * (-1.0f64).exp();
            assert!((r.speed() - want).abs() < 2e-3, "down {down}: {} Hz, want {want}", r.speed());
        }
    }

    #[test]
    fn rotor_turns_at_its_speed() {
        let mut r = Rotor::new(SR, 0.1, 0.1);
        r.settle(6.5);
        // 2 s at 6.5 Hz: 13 turns, the angle back where it started
        for _ in 0..96_000 {
            r.next(6.5);
        }
        let err = (r.angle() + 0.5).rem_euclid(1.0) - 0.5;
        assert!(err.abs() < 1e-9, "{err}");
    }

    #[test]
    fn braked_rotor_comes_to_rest() {
        let mut r = Rotor::new(SR, 0.3, 1.5);
        r.set_floor(0.1);
        r.settle(0.7);
        for _ in 0..(6.0 * SR) as usize {
            r.next(0.0);
        }
        assert_eq!(r.speed(), 0.0);
        let angle = r.angle();
        r.next(0.0);
        assert_eq!(r.angle(), angle);
    }

    /// Samples from the first crossing of `from` to the first of `to`
    fn crossing_time(x: &[f32], from: f32, to: f32) -> usize {
        let up = to > from;
        let start = x.iter().position(|v| if up { *v >= from } else { *v <= from }).unwrap_or(0);
        let end = x.iter().position(|v| if up { *v >= to } else { *v <= to }).unwrap_or(x.len());
        end - start
    }

    #[test]
    fn lamp_settles_where_it_says() {
        for current in [0.0, 0.3, 0.5, 1.0] {
            let mut lamp = Lamp::new(SR, 0.0);
            for _ in 0..48_000 {
                lamp.process(current);
            }
            // In f32 a slow one-pole stops a few 1e-5 short of its target
            let (got, want) = (lamp.conductance(), Lamp::steady(current));
            assert!((got - want).abs() < 1e-4, "{current}: {got}, steady {want}");
        }
    }

    #[test]
    fn lamp_lights_fast_and_lets_go_slowly() {
        // A step on and a step off: 10 % to 90 % of the swing
        let mut lamp = Lamp::new(SR, 0.0);
        let on: Vec<f32> = (0..24_000).map(|_| lamp.process(1.0)).collect();
        let off: Vec<f32> = (0..48_000).map(|_| lamp.process(0.0)).collect();
        let rise = crossing_time(&on, 0.1, 0.9) as f64 / SR * 1000.0;
        let fall = crossing_time(&off, 0.9, 0.1) as f64 / SR * 1000.0;
        println!("lamp and cell: rise {rise:.1} ms, fall {fall:.1} ms");
        assert!(fall > 3.0 * rise, "rise {rise} ms, fall {fall} ms");
    }

    #[test]
    fn lamp_sweep_shrinks_as_it_speeds_up() {
        let swing = |rate: f64| {
            let mut lamp = Lamp::new(SR, 0.5);
            let len = (4.0 * SR) as usize;
            let g: Vec<f32> = (0..len)
                .map(|n| {
                    let s = (std::f64::consts::TAU * rate * n as f64 / SR).sin() as f32;
                    lamp.process(0.5 + 0.5 * s)
                })
                .collect();
            let tail = &g[len / 2..];
            tail.iter().copied().fold(f32::MIN, f32::max) - tail.iter().copied().fold(f32::MAX, f32::min)
        };
        let (slow, fast) = (swing(0.5), swing(10.0));
        println!("lamp swing: {slow:.3} at 0.5 Hz, {fast:.3} at 10 Hz");
        assert!(slow > 0.95, "slow swing {slow}");
        assert!(fast < 0.8 * slow, "fast swing {fast}, slow {slow}");
    }

    #[test]
    fn rises_and_falls_at_their_own_pace() {
        let sr = 48_000.0;
        let mut lag = Lag::new(4.0, 40.0, sr, 0.0);
        // After the rise time: 1 − 1/e of the step
        for _ in 0..192 {
            lag.process(1.0);
        }
        assert!((lag.value() - (1.0 - (-1.0f32).exp())).abs() < 2e-3, "{}", lag.value());
        lag.reset(1.0);
        for _ in 0..1920 {
            lag.process(0.0);
        }
        assert!((lag.value() - (-1.0f32).exp()).abs() < 2e-3, "{}", lag.value());
    }
}
