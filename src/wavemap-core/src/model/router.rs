//! Router specifications (catalogue entries) and placed router instances.

use glam::DVec2;
use serde::{Deserialize, Serialize};

use super::{FloorId, RouterId};
use crate::error::{ValidationError, check_range};
use crate::materials::{Band, PerBand};

/// Wi-Fi standard.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WifiStandard {
    /// 802.11n (Wi-Fi 4).
    N,
    /// 802.11ac (Wi-Fi 5).
    Ac,
    /// 802.11ax (Wi-Fi 6).
    Ax,
    /// 802.11be (Wi-Fi 7).
    Be,
}

impl WifiStandard {
    /// Every standard, oldest first.
    pub const ALL: [Self; 4] = [Self::N, Self::Ac, Self::Ax, Self::Be];
}

/// Horizontal antenna radiation pattern.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum AntennaPattern {
    /// Same gain in every direction.
    Omni,
    /// Gain peaks along the router orientation and drops off-axis.
    Directional {
        /// Half-power beamwidth in degrees, `[10, 360]`.
        beamwidth_deg: f64,
        /// Attenuation behind the router relative to the main lobe, `[0, 40]` dB.
        front_to_back_db: f64,
    },
}

impl AntennaPattern {
    /// Checks the pattern parameters.
    pub fn validate(&self) -> Result<(), ValidationError> {
        if let AntennaPattern::Directional {
            beamwidth_deg,
            front_to_back_db,
        } = self
        {
            check_range("beamwidth_deg", *beamwidth_deg, 10.0, 360.0)?;
            check_range("front_to_back_db", *front_to_back_db, 0.0, 40.0)?;
        }
        Ok(())
    }
}

/// Catalogue description of a router model. Instances keep a copy (snapshot) of the spec.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RouterSpec {
    /// Catalogue identifier (stable string).
    pub id: String,
    /// Manufacturer.
    pub vendor: String,
    /// Model name.
    pub model: String,
    /// Highest supported standard.
    pub standard: WifiStandard,
    /// Number of antennas (limits the spatial streams).
    pub antennas: u8,
    /// Transmit power per band. Range `[0, 36]` dBm.
    pub tx_power_dbm: PerBand<f64>,
    /// Antenna gain per band. Range `[0, 15]` dBi.
    pub antenna_gain_dbi: PerBand<f64>,
    /// Configured channel width per band, one of 20/40/80/160/320 MHz.
    pub channel_width_mhz: PerBand<u16>,
    /// Radiation pattern.
    pub pattern: AntennaPattern,
}

impl RouterSpec {
    /// Generic dual-band Wi-Fi 6 router with 4 omni antennas (defaults of spec: 40 MHz at
    /// 2.4 GHz, 160 MHz at 5 GHz).
    pub fn generic() -> Self {
        Self {
            id: "generic-wifi6".into(),
            vendor: "Generic".into(),
            model: "Generic Wi-Fi 6".into(),
            standard: WifiStandard::Ax,
            antennas: 4,
            tx_power_dbm: PerBand::splat(20.0),
            antenna_gain_dbi: PerBand::splat(3.0),
            channel_width_mhz: PerBand {
                ghz2_4: 40,
                ghz5: 160,
            },
            pattern: AntennaPattern::Omni,
        }
    }

    /// Checks every numeric field.
    pub fn validate(&self) -> Result<(), ValidationError> {
        check_range("antennas", f64::from(self.antennas), 1.0, 16.0)?;
        for band in Band::ALL {
            check_range("tx_power_dbm", self.tx_power_dbm.get(band), 0.0, 36.0)?;
            check_range(
                "antenna_gain_dbi",
                self.antenna_gain_dbi.get(band),
                0.0,
                15.0,
            )?;
            let w = self.channel_width_mhz.get(band);
            if ![20, 40, 80, 160, 320].contains(&w) {
                return Err(ValidationError::OutOfRange {
                    name: "channel_width_mhz".into(),
                    value: f64::from(w),
                    min: 20.0,
                    max: 320.0,
                });
            }
        }
        self.pattern.validate()
    }
}

/// A router placed on a floor.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RouterInstance {
    /// Stable id.
    pub id: RouterId,
    /// User-visible name.
    pub name: String,
    /// Floor the router stands on.
    pub floor: FloorId,
    /// Position on the floor plan (metres).
    pub position: DVec2,
    /// Height above the floor. Range `[0, 5]`.
    pub height_m: f64,
    /// Orientation of the main lobe, degrees counter-clockwise from +X.
    pub rotation_deg: f64,
    /// Snapshot of the catalogue spec at placement time.
    pub spec: RouterSpec,
}

impl RouterInstance {
    /// Checks the instance parameters and the embedded spec.
    pub fn validate(&self) -> Result<(), ValidationError> {
        check_range("position_x_m", self.position.x, -1.0e6, 1.0e6)?;
        check_range("position_y_m", self.position.y, -1.0e6, 1.0e6)?;
        check_range("height_m", self.height_m, 0.0, 5.0)?;
        check_range("rotation_deg", self.rotation_deg, -360.0, 360.0)?;
        self.spec.validate()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generic_spec_is_valid() {
        assert!(RouterSpec::generic().validate().is_ok());
    }

    #[test]
    fn invalid_spec_fields_are_rejected() {
        let mut s = RouterSpec::generic();
        s.tx_power_dbm.ghz5 = f64::NAN;
        assert!(s.validate().is_err());
        let mut s = RouterSpec::generic();
        s.channel_width_mhz.ghz2_4 = 30;
        assert!(s.validate().is_err());
        let mut s = RouterSpec::generic();
        s.antennas = 0;
        assert!(s.validate().is_err());
        let mut s = RouterSpec::generic();
        s.pattern = AntennaPattern::Directional {
            beamwidth_deg: 5.0,
            front_to_back_db: 10.0,
        };
        assert!(s.validate().is_err());
    }
}
