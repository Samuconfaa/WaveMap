//! Horizontal antenna pattern.
//!
//! Directional pattern (simple Gaussian-like main lobe, an approximation chosen for v1):
//! `g(Δ) = max(−12·(Δ / beamwidth)², −front_to_back_db)`, so the gain is −3 dB at half the
//! beamwidth (the half-power definition) and never drops below the front-to-back ratio.

use glam::DVec2;
use wavemap_core::model::AntennaPattern;

/// Gain relative to the peak (dB, `<= 0`) towards `to_rx` for a router oriented at
/// `rotation_deg` (counter-clockwise from +X). A zero vector (receiver on the router) is
/// treated as on-axis.
pub fn pattern_gain_db(pattern: &AntennaPattern, rotation_deg: f64, to_rx: DVec2) -> f64 {
    let AntennaPattern::Directional {
        beamwidth_deg,
        front_to_back_db,
    } = pattern
    else {
        return 0.0;
    };
    if to_rx.length_squared() < 1e-18 {
        return 0.0;
    }
    let bearing_deg = to_rx.y.atan2(to_rx.x).to_degrees();
    let delta = wrap_deg(bearing_deg - rotation_deg);
    let ratio = delta / beamwidth_deg;
    (-12.0 * ratio * ratio).max(-front_to_back_db)
}

/// Wraps an angle to `[-180, 180]`.
fn wrap_deg(a: f64) -> f64 {
    let m = a.rem_euclid(360.0);
    if m > 180.0 { m - 360.0 } else { m }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECTOR: AntennaPattern = AntennaPattern::Directional {
        beamwidth_deg: 60.0,
        front_to_back_db: 20.0,
    };

    #[test]
    fn omni_is_flat() {
        assert_eq!(
            pattern_gain_db(&AntennaPattern::Omni, 30.0, DVec2::new(-1.0, 0.2)),
            0.0
        );
    }

    #[test]
    fn t28_sector_drops_off_axis() {
        let front = pattern_gain_db(&SECTOR, 0.0, DVec2::X);
        let half = pattern_gain_db(
            &SECTOR,
            0.0,
            DVec2::new(30f64.to_radians().cos(), 30f64.to_radians().sin()),
        );
        let side = pattern_gain_db(&SECTOR, 0.0, DVec2::Y);
        let back = pattern_gain_db(&SECTOR, 0.0, DVec2::NEG_X);
        assert!(front.abs() < 1e-9);
        assert!((half + 3.0).abs() < 1e-9, "-3 dB at half the beamwidth");
        assert!((side + 20.0).abs() < 1e-9, "clamped to front-to-back");
        assert!((back + 20.0).abs() < 1e-9);
    }

    #[test]
    fn rotation_moves_the_lobe() {
        let g = pattern_gain_db(&SECTOR, 90.0, DVec2::Y);
        assert!(g.abs() < 1e-9);
        let wrapped = pattern_gain_db(&SECTOR, 350.0, DVec2::new(1.0, 0.0));
        assert!(wrapped < 0.0 && wrapped > -3.0);
    }
}
