//! Input calibration: how many volts the host's full scale stands for.
//!
//! A plugin that models a circuit in volts takes 1.0 at full scale as
//! 1 V. On a real interface, full scale is the interface's maximum input
//! level, often +6 to +16 dBu, so the same guitar reaches the circuit
//! hotter or colder than at its pedal input. The host knows that level
//! and sets it on the port with the [`Role::InputCalibration`] role
//! ([`Port::input_calibration`]); the plugin scales its input into volts
//! with [`InputCalibration`] and scales its output back, so the
//! calibration changes how hard the circuit is driven, not the output
//! level of a clean signal.
//!
//! The default, [`DEFAULT_DBU`], is the old convention (a 1 V peak sine
//! at full scale): a host that does not know the role leaves the plugin
//! exactly as it was.

use crate::desc::{Param, Port, Unit};
use crate::view::Role;
use orx_dsp::math::db_to_gain;
use orx_dsp::{Smoother, Smoothing};

/// Symbol of the calibration port
pub const SYMBOL: &str = "input_level";

/// Level of a sine whose peak is 1 V, dBu (0 dBu = √0.6 V RMS):
/// 20·log10((1/√2) / √0.6)
pub const DEFAULT_DBU: f32 = -0.791_812_4;

/// The calibration parameter: dBu of a full-scale sine, -10 to +24
pub const PARAM: Param = Param::float(DEFAULT_DBU, -10.0, 24.0)
    .unit(Unit::Db)
    .smooth(Smoothing::Linear { ms: 50.0 })
    .role(Role::InputCalibration);

impl Port {
    /// The input calibration, symbol `input_level` (see [`crate::calibration`])
    pub const fn input_calibration() -> Self {
        Port::param(SYMBOL, "Input Level", PARAM).comment(
            "Set by the host: the analog level, in dBu, of a full-scale sine at the audio interface's input. The circuit is driven as hard as a guitar at that interface would drive the real pedal; a clean signal keeps its output level.",
        )
    }
}

/// The input and output gains of a calibration, smoothed
#[derive(Debug, Clone)]
pub struct InputCalibration {
    level: Smoother,
    gain: f32,
    inverse: f32,
}

impl InputCalibration {
    pub fn new(sample_rate: f64) -> Self {
        Self { level: Smoother::new(PARAM.smoothing, sample_rate as f32, DEFAULT_DBU), gain: 1.0, inverse: 1.0 }
    }

    /// Jump to `dbu` (fresh start, no sound out yet)
    pub fn reset(&mut self, dbu: f32) {
        self.level.reset(dbu);
        self.update();
    }

    /// Ramp to `dbu`
    pub fn set_target(&mut self, dbu: f32) {
        self.level.set_target(dbu);
    }

    /// Gain into the circuit and its inverse out of it, for the next
    /// sample. Exactly (1, 1) at [`DEFAULT_DBU`].
    #[inline]
    pub fn next(&mut self) -> (f32, f32) {
        if !self.level.is_settled() {
            self.level.next();
            self.update();
        }
        (self.gain, self.inverse)
    }

    fn update(&mut self) {
        let db = self.level.current() - DEFAULT_DBU;
        self.gain = db_to_gain(db);
        self.inverse = db_to_gain(-db);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_is_a_one_volt_peak_sine() {
        let rms = core::f64::consts::FRAC_1_SQRT_2;
        let dbu = 20.0 * (rms / 0.6f64.sqrt()).log10();
        assert!((dbu - f64::from(DEFAULT_DBU)).abs() < 1e-6, "{dbu}");
    }

    #[test]
    fn the_default_leaves_the_signal_alone() {
        let mut c = InputCalibration::new(48_000.0);
        c.reset(DEFAULT_DBU);
        assert_eq!(c.next(), (1.0, 1.0));
    }

    #[test]
    fn six_db_more_drives_twice_as_hard_and_compensates() {
        let mut c = InputCalibration::new(48_000.0);
        c.reset(DEFAULT_DBU + 6.0206);
        let (g, inv) = c.next();
        assert!((g - 2.0).abs() < 1e-3 && (g * inv - 1.0).abs() < 1e-6, "{g} {inv}");
    }

    #[test]
    fn changes_ramp() {
        let mut c = InputCalibration::new(48_000.0);
        c.reset(DEFAULT_DBU);
        c.set_target(DEFAULT_DBU + 12.0);
        let mut last = 1.0;
        for _ in 0..2400 {
            let (g, _) = c.next();
            assert!(g >= last && g - last < 0.01, "{last} -> {g}");
            last = g;
        }
        assert!((last - db_to_gain(12.0)).abs() < 1e-5);
    }
}
