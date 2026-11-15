//! Received power -> estimated throughput (Mbps), from the project's [`ThroughputTable`].
//!
//! `Mbps = streams × rate_per_stream(standard, MCS) × width_factor × MAC efficiency`, with the
//! highest MCS whose minimum RSSI (shifted by `10·log10(W/20)` dB for a channel of `W` MHz) is
//! not above the received power. Consistency rules (`docs/architecture.md`, "Throughput"):
//! - 802.11ac exists only at 5 GHz: at 2.4 GHz an `ac` router works as `n`;
//! - the channel width is capped by what the standard allows on the band (n: 40 MHz;
//!   ac/ax/be at 5 GHz: 160 MHz; ax/be at 2.4 GHz: 40 MHz; 320 MHz needs 6 GHz, out of scope);
//! - streams = antennas, capped by the standard (n 4, ac 8, ax 8, be 16);
//! - the link drops below `max(sensitivity, MCS 0 threshold at the width)`: 0 Mbps.
//!
//! The result is a theoretical maximum for a generic client (no interference, no client
//! limits); the UI says so.

use wavemap_core::model::WifiStandard;
use wavemap_core::{Band, ThroughputTable};

use crate::model_trait::{FloorResult, NO_ROUTER, RouterSnapshot};

/// Largest number of spatial streams of `s`.
pub fn max_streams(s: WifiStandard) -> u8 {
    match s {
        WifiStandard::N => 4,
        WifiStandard::Ac | WifiStandard::Ax => 8,
        WifiStandard::Be => 16,
    }
}

/// Widest channel `s` can use on `band` (MHz).
pub fn max_width_mhz(s: WifiStandard, band: Band) -> u16 {
    match (s, band) {
        (WifiStandard::N, _) | (_, Band::Ghz2_4) => 40,
        (_, Band::Ghz5) => 160,
    }
}

/// Effective link parameters of one router on one band, after the consistency rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Link {
    /// Standard actually used (an `ac` router at 2.4 GHz uses `n`).
    pub standard: WifiStandard,
    /// Spatial streams.
    pub streams: u8,
    /// Channel width (MHz).
    pub width_mhz: u16,
}

impl Link {
    /// Applies the consistency rules to the router's declared values.
    pub fn new(standard: WifiStandard, antennas: u8, width_mhz: u16, band: Band) -> Self {
        let standard = match (standard, band) {
            (WifiStandard::Ac, Band::Ghz2_4) => WifiStandard::N,
            (s, _) => s,
        };
        Self {
            standard,
            streams: antennas.clamp(1, max_streams(standard)),
            width_mhz: width_mhz.clamp(20, max_width_mhz(standard, band)),
        }
    }

    /// Link of a router snapshot on `band`.
    pub fn of(r: &RouterSnapshot, band: Band) -> Self {
        Self::new(r.standard, r.antennas, r.channel_width_mhz, band)
    }

    /// Shift of the RSSI thresholds for the channel width: `10·log10(W/20)` dB.
    pub fn width_offset_db(&self) -> f64 {
        10.0 * (f64::from(self.width_mhz) / 20.0).log10()
    }
}

/// Power below which the link is lost: `max(sensitivity, MCS 0 threshold at the width)`.
pub fn connection_threshold_dbm(table: &ThroughputTable, link: &Link, sensitivity_dbm: f64) -> f64 {
    let mcs0 = table
        .min_rssi_20mhz_dbm
        .first()
        .copied()
        .unwrap_or(f64::INFINITY);
    sensitivity_dbm.max(mcs0 + link.width_offset_db())
}

/// Highest usable MCS at `power_dbm`, or `None` when the link is lost.
pub fn mcs_at(
    table: &ThroughputTable,
    link: &Link,
    sensitivity_dbm: f64,
    power_dbm: f64,
) -> Option<usize> {
    let threshold = connection_threshold_dbm(table, link, sensitivity_dbm);
    // NaN power never connects.
    if power_dbm.partial_cmp(&threshold).is_none_or(|o| o.is_lt()) {
        return None;
    }
    let rates = table.rate_20mhz_mbps.get(link.standard);
    let offset = link.width_offset_db();
    table
        .min_rssi_20mhz_dbm
        .iter()
        .take(rates.len())
        .rposition(|&t| t + offset <= power_dbm)
}

/// Estimated throughput (Mbps) at `power_dbm`; 0 when the link is lost.
pub fn mbps(table: &ThroughputTable, link: &Link, sensitivity_dbm: f64, power_dbm: f64) -> f64 {
    let Some(mcs) = mcs_at(table, link, sensitivity_dbm, power_dbm) else {
        return 0.0;
    };
    let rate = table.rate_20mhz_mbps.get(link.standard)[mcs];
    let width = table.width_factors(link.standard).get(link.width_mhz);
    f64::from(link.streams) * rate * width * table.mac_efficiency
}

/// Throughput of every cell of `result`, using the link of the serving router (`links` is
/// indexed like `SimRequest::routers`). Unserved cells give 0. Computed from the stored powers,
/// so a change of the table or of the sensitivity needs no new simulation.
pub fn throughput_grid(
    result: &FloorResult,
    links: &[Link],
    table: &ThroughputTable,
    sensitivity_dbm: f64,
) -> Vec<f32> {
    result
        .power_dbm
        .iter()
        .zip(&result.best_router)
        .map(|(&p, &r)| {
            if r == NO_ROUTER {
                return 0.0;
            }
            links.get(usize::from(r)).map_or(0.0, |link| {
                mbps(table, link, sensitivity_dbm, f64::from(p)) as f32
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn width_offset_is_3_db_per_doubling() {
        let l = Link::new(WifiStandard::Ax, 2, 40, Band::Ghz5);
        assert!((l.width_offset_db() - 3.0103).abs() < 1e-3);
        let l = Link::new(WifiStandard::Ax, 2, 20, Band::Ghz5);
        assert_eq!(l.width_offset_db(), 0.0);
    }

    #[test]
    fn width_is_capped_by_standard_and_band() {
        assert_eq!(Link::new(WifiStandard::N, 2, 160, Band::Ghz5).width_mhz, 40);
        assert_eq!(
            Link::new(WifiStandard::Ax, 2, 160, Band::Ghz2_4).width_mhz,
            40
        );
        assert_eq!(
            Link::new(WifiStandard::Be, 2, 320, Band::Ghz5).width_mhz,
            160
        );
        assert_eq!(Link::new(WifiStandard::Ac, 2, 80, Band::Ghz5).width_mhz, 80);
    }

    #[test]
    fn ac_at_2_4_ghz_works_as_n() {
        let l = Link::new(WifiStandard::Ac, 8, 40, Band::Ghz2_4);
        assert_eq!(l.standard, WifiStandard::N);
        assert_eq!(l.streams, 4);
    }
}
