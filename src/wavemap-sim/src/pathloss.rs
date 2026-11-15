//! Distance-dependent loss: `PL(d) = FSPL(1 m, f) + 10 n log10(d / 1 m)`.

use std::f64::consts::PI;

/// Speed of light in vacuum, m/s.
pub const SPEED_OF_LIGHT_M_S: f64 = 299_792_458.0;
/// Reference distance `d0` and also the smallest distance used in the formula: closer than 1 m
/// the far-field model is meaningless, so the loss is held at its 1 m value.
pub const MIN_DISTANCE_M: f64 = 1.0;

/// Free-space path loss at 1 m for a frequency in GHz (about 40.2 dB at 2.45 GHz).
pub fn fspl_1m_db(frequency_ghz: f64) -> f64 {
    20.0 * (4.0 * PI * frequency_ghz * 1e9 / SPEED_OF_LIGHT_M_S).log10()
}

/// Path loss in dB at a 3D distance `distance_m` with exponent `exponent`.
pub fn path_loss_db(distance_m: f64, frequency_ghz: f64, exponent: f64) -> f64 {
    let d = distance_m.max(MIN_DISTANCE_M);
    fspl_1m_db(frequency_ghz) + 10.0 * exponent * d.log10()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fspl_at_one_metre_matches_the_documented_values() {
        assert!((fspl_1m_db(2.45) - 40.2).abs() < 0.1);
        assert!((fspl_1m_db(5.5) - 47.3).abs() < 0.1);
    }

    #[test]
    fn distances_below_one_metre_are_clamped() {
        assert_eq!(path_loss_db(0.0, 2.45, 2.0), path_loss_db(1.0, 2.45, 2.0));
    }
}
