//! Throughput table: PHY rate per stream for each MCS, channel-width factors, minimum RSSI per
//! MCS and MAC efficiency. Part of the project (configurable, saved in the file).
//!
//! Default values (checked in it-10, see `docs/api-notes.md`):
//! - per-stream PHY rates at 20 MHz with 0.8 µs guard interval from the MCS tables of
//!   IEEE 802.11n (HT), 802.11ac (VHT), 802.11ax (HE) and 802.11be (EHT);
//! - width factors are the ratios between the 40/80/160 MHz and the 20 MHz rates of the same
//!   tables (HT/VHT: 135/65, 292.5/65, 585/65; HE/EHT: 286.8/143.4, 600.5/143.4, 1201/143.4);
//! - minimum RSSI per MCS at 20 MHz from the receiver minimum input sensitivity tables of the
//!   same standards (MCS 0-11); MCS 12-13 (EHT, 4096-QAM) are approximations.
//!
//! The table is an approximation: the throughput it gives is a theoretical maximum for a
//! generic client.

use serde::{Deserialize, Serialize};

use crate::error::{ValidationError, check_range};
use crate::model::WifiStandard;

/// Highest MCS index described by the table (EHT MCS 13).
pub const MAX_MCS: usize = 13;
/// Upper sanity bound for a per-stream rate (Mbps).
const MAX_RATE_MBPS: f64 = 10_000.0;

/// One value per Wi-Fi standard.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PerStandard<T> {
    /// 802.11n.
    pub n: T,
    /// 802.11ac.
    pub ac: T,
    /// 802.11ax.
    pub ax: T,
    /// 802.11be.
    pub be: T,
}

impl<T> PerStandard<T> {
    /// Value for `s`.
    pub fn get(&self, s: WifiStandard) -> &T {
        match s {
            WifiStandard::N => &self.n,
            WifiStandard::Ac => &self.ac,
            WifiStandard::Ax => &self.ax,
            WifiStandard::Be => &self.be,
        }
    }

    /// Mutable value for `s`.
    pub fn get_mut(&mut self, s: WifiStandard) -> &mut T {
        match s {
            WifiStandard::N => &mut self.n,
            WifiStandard::Ac => &mut self.ac,
            WifiStandard::Ax => &mut self.ax,
            WifiStandard::Be => &mut self.be,
        }
    }
}

/// Rate multiplier of each channel width relative to 20 MHz.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WidthFactors {
    /// 40 MHz.
    pub mhz40: f64,
    /// 80 MHz.
    pub mhz80: f64,
    /// 160 MHz.
    pub mhz160: f64,
}

impl WidthFactors {
    /// Factor for `width_mhz` (20 MHz and unknown widths below 40 give 1).
    pub fn get(&self, width_mhz: u16) -> f64 {
        match width_mhz {
            w if w >= 160 => self.mhz160,
            w if w >= 80 => self.mhz80,
            w if w >= 40 => self.mhz40,
            _ => 1.0,
        }
    }

    fn validate(&self, name: &str) -> Result<(), ValidationError> {
        for v in [self.mhz40, self.mhz80, self.mhz160] {
            check_range(name, v, 1.0, 32.0)?;
        }
        if self.mhz40 > self.mhz80 || self.mhz80 > self.mhz160 {
            return Err(ValidationError::NotIncreasing {
                name: name.into(),
                index: if self.mhz40 > self.mhz80 { 1 } else { 2 },
            });
        }
        Ok(())
    }
}

/// The throughput table. See the module documentation for the source of the defaults.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ThroughputTable {
    /// Share of the PHY rate left after MAC overhead. Range `[0.01, 1]`, default 0.65.
    pub mac_efficiency: f64,
    /// Per-stream PHY rate at 20 MHz (Mbps), indexed by MCS. Non-decreasing, non-negative.
    pub rate_20mhz_mbps: PerStandard<Vec<f64>>,
    /// Width factors for 802.11n and 802.11ac.
    pub width_factor_n_ac: WidthFactors,
    /// Width factors for 802.11ax and 802.11be.
    pub width_factor_ax_be: WidthFactors,
    /// Minimum RSSI for each MCS at 20 MHz (dBm). Strictly increasing; at least as many
    /// entries as the longest rate list.
    pub min_rssi_20mhz_dbm: Vec<f64>,
}

impl Default for ThroughputTable {
    fn default() -> Self {
        let n = vec![6.5, 13.0, 19.5, 26.0, 39.0, 52.0, 58.5, 65.0];
        let mut ac = n.clone();
        ac.extend([78.0, 86.7]);
        let ax = vec![
            8.6, 17.2, 25.8, 34.4, 51.6, 68.8, 77.4, 86.0, 103.2, 114.7, 129.0, 143.4,
        ];
        let mut be = ax.clone();
        be.extend([154.9, 172.1]);
        Self {
            mac_efficiency: 0.65,
            rate_20mhz_mbps: PerStandard { n, ac, ax, be },
            width_factor_n_ac: WidthFactors {
                mhz40: 2.08,
                mhz80: 4.5,
                mhz160: 9.0,
            },
            width_factor_ax_be: WidthFactors {
                mhz40: 2.0,
                mhz80: 4.19,
                mhz160: 8.38,
            },
            min_rssi_20mhz_dbm: vec![
                -82.0, -79.0, -77.0, -74.0, -70.0, -66.0, -65.0, -64.0, -59.0, -57.0, -54.0, -52.0,
                -50.0, -48.0,
            ],
        }
    }
}

impl ThroughputTable {
    /// Checks every rule (EC-12): finite values in range, rates non-decreasing, thresholds
    /// strictly increasing and long enough for every rate list.
    pub fn validate(&self) -> Result<(), ValidationError> {
        check_range("mac_efficiency", self.mac_efficiency, 0.01, 1.0)?;
        let thr = &self.min_rssi_20mhz_dbm;
        check_len("min_rssi_20mhz_dbm", thr.len(), MAX_MCS + 1)?;
        for (i, &v) in thr.iter().enumerate() {
            check_range("min_rssi_20mhz_dbm", v, -120.0, 0.0)?;
            if i > 0 && v <= thr[i - 1] {
                return Err(ValidationError::NotIncreasing {
                    name: "min_rssi_20mhz_dbm".into(),
                    index: i,
                });
            }
        }
        for s in WifiStandard::ALL {
            let rates = self.rate_20mhz_mbps.get(s);
            check_len("rate_20mhz_mbps", rates.len(), thr.len())?;
            for (i, &v) in rates.iter().enumerate() {
                check_range("rate_20mhz_mbps", v, 0.0, MAX_RATE_MBPS)?;
                if i > 0 && v < rates[i - 1] {
                    return Err(ValidationError::NotIncreasing {
                        name: "rate_20mhz_mbps".into(),
                        index: i,
                    });
                }
            }
        }
        self.width_factor_n_ac.validate("width_factor_n_ac")?;
        self.width_factor_ax_be.validate("width_factor_ax_be")
    }

    /// Width factors used by `s`.
    pub fn width_factors(&self, s: WifiStandard) -> &WidthFactors {
        match s {
            WifiStandard::N | WifiStandard::Ac => &self.width_factor_n_ac,
            WifiStandard::Ax | WifiStandard::Be => &self.width_factor_ax_be,
        }
    }
}

fn check_len(name: &str, len: usize, max: usize) -> Result<(), ValidationError> {
    if len == 0 || len > max {
        return Err(ValidationError::BadLength {
            name: name.into(),
            len,
            max,
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_table_is_valid() {
        assert_eq!(ThroughputTable::default().validate(), Ok(()));
    }

    #[test]
    fn width_factors_match_the_standard_rate_ratios() {
        let t = ThroughputTable::default();
        // 802.11ac MCS 7, 1 stream: 65 / 135 / 292.5 / 585 Mbps at 20/40/80/160 MHz.
        let f = t.width_factors(WifiStandard::Ac);
        assert!((65.0 * f.get(40) - 135.0).abs() < 1.0);
        assert!((65.0 * f.get(80) - 292.5).abs() < 1.0);
        assert!((65.0 * f.get(160) - 585.0).abs() < 1.0);
        // 802.11ax MCS 11, 1 stream: 143.4 / 286.8 / 600.5 / 1201 Mbps.
        let f = t.width_factors(WifiStandard::Ax);
        assert!((143.4 * f.get(40) - 286.8).abs() < 1.0);
        assert!((143.4 * f.get(80) - 600.5).abs() < 1.5);
        assert!((143.4 * f.get(160) - 1201.0).abs() < 2.0);
        assert_eq!(f.get(20), 1.0);
    }

    #[test]
    fn non_monotonic_thresholds_are_rejected() {
        let mut t = ThroughputTable::default();
        t.min_rssi_20mhz_dbm[3] = -80.0;
        assert_eq!(
            t.validate(),
            Err(ValidationError::NotIncreasing {
                name: "min_rssi_20mhz_dbm".into(),
                index: 3
            })
        );
    }

    #[test]
    fn decreasing_rates_and_bad_values_are_rejected() {
        let mut t = ThroughputTable::default();
        t.rate_20mhz_mbps.ax[5] = 1.0;
        assert!(matches!(
            t.validate(),
            Err(ValidationError::NotIncreasing { index: 5, .. })
        ));
        let mut t = ThroughputTable::default();
        t.rate_20mhz_mbps.n[0] = -1.0;
        assert!(t.validate().is_err());
        let t = ThroughputTable {
            mac_efficiency: f64::NAN,
            ..ThroughputTable::default()
        };
        assert!(t.validate().is_err());
        let mut t = ThroughputTable::default();
        t.min_rssi_20mhz_dbm.truncate(10);
        assert!(matches!(
            t.validate(),
            Err(ValidationError::BadLength { name, .. }) if name == "rate_20mhz_mbps"
        ));
        let mut t = ThroughputTable::default();
        t.width_factor_ax_be.mhz80 = 10.0;
        assert!(t.validate().is_err());
    }
}
