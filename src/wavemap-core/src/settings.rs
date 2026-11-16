//! Simulation settings with documented defaults and valid ranges.

use serde::{Deserialize, Serialize};

use crate::error::{ValidationError, check_range};
use crate::materials::PerBand;

/// Minimum result-grid cell size.
pub const MIN_GRID_M: f64 = 0.05;
/// Maximum result-grid cell size (coarsest degradation level is 1.0 m).
pub const MAX_GRID_M: f64 = 1.0;
/// Valid range of the dead-zone threshold and of the sensitivity (dBm). The UI sliders use it
/// too, so every valid project value can be shown and edited.
pub const POWER_LEVEL_RANGE_DBM: (f64, f64) = (-110.0, -40.0);

/// Parameters of a simulation run. All fields have a default and a validated range.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SimSettings {
    /// Result grid cell size. Range `[0.05, 1.0]`, default 0.25.
    pub grid_m: f64,
    /// Receiver height above the floor. Range `[0.0, 5.0]`, default 1.0.
    pub receiver_height_m: f64,
    /// Receiver antenna gain. Range `[-10, 10]`, default 0.
    pub receiver_gain_dbi: f64,
    /// Receiver sensitivity (below this the link is considered lost). Range `[-110, -40]`,
    /// default -90.
    pub sensitivity_dbm: f64,
    /// Dead-zone threshold. Range `[-110, -40]`, default -75 (spec F4.3).
    pub dead_zone_threshold_dbm: f64,
    /// Path-loss exponent `n` per band. Range `[1.5, 4.0]`, default 2.0.
    pub path_loss_exponent: PerBand<f64>,
    /// Maximum reflection order. Range `0..=2`, default 2.
    pub max_reflection_order: u8,
    /// Maximum number of consecutive diffractions. Range `0..=3`, default 2.
    pub max_diffraction_order: u8,
    /// Time budget per floor. Range `[1, 3600]`, default 60.
    pub time_budget_s: f64,
}

impl Default for SimSettings {
    fn default() -> Self {
        Self {
            grid_m: 0.25,
            receiver_height_m: 1.0,
            receiver_gain_dbi: 0.0,
            sensitivity_dbm: -90.0,
            dead_zone_threshold_dbm: -75.0,
            path_loss_exponent: PerBand::splat(2.0),
            max_reflection_order: 2,
            max_diffraction_order: 2,
            time_budget_s: 60.0,
        }
    }
}

impl SimSettings {
    /// Checks every field against its valid range.
    pub fn validate(&self) -> Result<(), ValidationError> {
        check_range("grid_m", self.grid_m, MIN_GRID_M, MAX_GRID_M)?;
        check_range("receiver_height_m", self.receiver_height_m, 0.0, 5.0)?;
        check_range("receiver_gain_dbi", self.receiver_gain_dbi, -10.0, 10.0)?;
        let (lo, hi) = POWER_LEVEL_RANGE_DBM;
        check_range("sensitivity_dbm", self.sensitivity_dbm, lo, hi)?;
        check_range(
            "dead_zone_threshold_dbm",
            self.dead_zone_threshold_dbm,
            lo,
            hi,
        )?;
        check_range(
            "path_loss_exponent",
            self.path_loss_exponent.ghz2_4,
            1.5,
            4.0,
        )?;
        check_range("path_loss_exponent", self.path_loss_exponent.ghz5, 1.5, 4.0)?;
        check_range(
            "max_reflection_order",
            f64::from(self.max_reflection_order),
            0.0,
            2.0,
        )?;
        check_range(
            "max_diffraction_order",
            f64::from(self.max_diffraction_order),
            0.0,
            3.0,
        )?;
        check_range("time_budget_s", self.time_budget_s, 1.0, 3600.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_valid() {
        assert!(SimSettings::default().validate().is_ok());
    }

    #[test]
    fn e11_dead_zone_threshold_out_of_range_is_rejected() {
        for v in [-39.0, -111.0, f64::NAN, f64::INFINITY] {
            let s = SimSettings {
                dead_zone_threshold_dbm: v,
                ..SimSettings::default()
            };
            assert!(s.validate().is_err(), "{v}");
        }
        for v in [POWER_LEVEL_RANGE_DBM.0, POWER_LEVEL_RANGE_DBM.1] {
            let s = SimSettings {
                dead_zone_threshold_dbm: v,
                ..SimSettings::default()
            };
            assert!(s.validate().is_ok(), "{v}");
        }
    }

    #[test]
    fn grid_below_minimum_is_rejected() {
        let s = SimSettings {
            grid_m: 0.04,
            ..SimSettings::default()
        };
        assert!(s.validate().is_err());
    }

    #[test]
    fn out_of_range_orders_and_nan_are_rejected() {
        let d = SimSettings::default;
        let bad = [
            SimSettings {
                max_reflection_order: 3,
                ..d()
            },
            SimSettings {
                max_diffraction_order: 4,
                ..d()
            },
            SimSettings {
                sensitivity_dbm: f64::NAN,
                ..d()
            },
            SimSettings {
                path_loss_exponent: PerBand {
                    ghz2_4: 2.0,
                    ghz5: 5.0,
                },
                ..d()
            },
        ];
        for s in bad {
            assert!(s.validate().is_err(), "{s:?}");
        }
    }
}
