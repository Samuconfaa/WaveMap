//! Residual statistics and the deterministic training / validation split.

/// Fixed seed of the split and of the multi-start perturbations: the same measurements
/// always give the same calibration.
pub const SEED: u64 = 0x5EED_CA11_B8A7_E000;

/// Fraction of the measurements kept for validation.
pub const VALIDATION_FRACTION: f64 = 0.2;

/// SplitMix64 (Steele, Lea, Flood 2014): a tiny, well-mixed generator. Not cryptographic;
/// used only for reproducible shuffles and perturbations.
#[derive(Debug, Clone)]
pub struct SplitMix64(u64);

impl SplitMix64 {
    /// Generator starting from `seed`.
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }

    /// Next 64-bit value.
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform value in `[0, 1)`.
    pub fn next_f64(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }

    /// Uniform index in `0..n` (`n > 0`).
    pub fn below(&mut self, n: usize) -> usize {
        (self.next_f64() * n as f64) as usize % n.max(1)
    }
}

/// Indices `0..n` split into (training, validation), both sorted. The validation set has
/// `round(0.2 n)` entries, at least one when `n >= 2`, chosen by a seeded Fisher-Yates shuffle.
pub fn split(n: usize, seed: u64) -> (Vec<usize>, Vec<usize>) {
    let mut idx: Vec<usize> = (0..n).collect();
    let mut rng = SplitMix64::new(seed);
    for i in (1..n).rev() {
        idx.swap(i, rng.below(i + 1));
    }
    let k = if n >= 2 {
        ((n as f64 * VALIDATION_FRACTION).round() as usize).clamp(1, n - 1)
    } else {
        0
    };
    let mut val = idx[..k].to_vec();
    let mut train = idx[k..].to_vec();
    val.sort_unstable();
    train.sort_unstable();
    (train, val)
}

/// Error statistics of a set of residuals (`predicted − measured`, dB).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Stats {
    /// Number of residuals.
    pub count: usize,
    /// Root mean square error.
    pub rmse_db: f64,
    /// Mean absolute error.
    pub mae_db: f64,
    /// Mean error: positive when the model is too optimistic.
    pub bias_db: f64,
    /// Largest absolute error.
    pub max_abs_db: f64,
}

impl Stats {
    /// Statistics of `residuals` (all zero when empty).
    pub fn of(residuals: &[f64]) -> Self {
        if residuals.is_empty() {
            return Self::default();
        }
        let n = residuals.len() as f64;
        Self {
            count: residuals.len(),
            rmse_db: (residuals.iter().map(|r| r * r).sum::<f64>() / n).sqrt(),
            mae_db: residuals.iter().map(|r| r.abs()).sum::<f64>() / n,
            bias_db: residuals.iter().sum::<f64>() / n,
            max_abs_db: residuals.iter().fold(0.0, |m, r| m.max(r.abs())),
        }
    }
}

/// Errors on the training and validation sets.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SplitStats {
    /// Measurements used by the fit.
    pub training: Stats,
    /// Measurements kept aside to check the fit.
    pub validation: Stats,
}

impl SplitStats {
    /// Statistics of `residuals` split by the index lists.
    pub fn of(residuals: &[f64], train: &[usize], val: &[usize]) -> Self {
        let pick = |idx: &[usize]| -> Vec<f64> { idx.iter().map(|&i| residuals[i]).collect() };
        Self {
            training: Stats::of(&pick(train)),
            validation: Stats::of(&pick(val)),
        }
    }
}

/// Errors before and after the fit.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Report {
    /// With the project parameters.
    pub before: SplitStats,
    /// With the calibrated parameters.
    pub after: SplitStats,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stats_of_known_residuals() {
        let s = Stats::of(&[3.0, -4.0, 1.0]);
        assert_eq!(s.count, 3);
        assert!((s.rmse_db - (26.0f64 / 3.0).sqrt()).abs() < 1e-12);
        assert!((s.mae_db - 8.0 / 3.0).abs() < 1e-12);
        assert!(s.bias_db.abs() < 1e-12);
        assert_eq!(s.max_abs_db, 4.0);
        assert_eq!(Stats::of(&[]), Stats::default());
    }

    #[test]
    fn split_is_deterministic_disjoint_and_80_20() {
        let (t, v) = split(50, SEED);
        assert_eq!((t.len(), v.len()), (40, 10));
        assert_eq!(split(50, SEED), (t.clone(), v.clone()));
        let mut all: Vec<usize> = t.iter().chain(&v).copied().collect();
        all.sort_unstable();
        assert_eq!(all, (0..50).collect::<Vec<_>>());
        // Not simply the last 20%.
        assert_ne!(v, (40..50).collect::<Vec<_>>());
        assert_eq!(split(10, SEED).1.len(), 2);
        assert_eq!(split(1, SEED), (vec![0], vec![]));
    }

    #[test]
    fn generator_is_uniform_enough() {
        let mut r = SplitMix64::new(1);
        let mean = (0..10_000).map(|_| r.next_f64()).sum::<f64>() / 10_000.0;
        assert!((mean - 0.5).abs() < 0.02);
    }
}
