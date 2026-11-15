//! Power arithmetic: dBm <-> mW conversion, incoherent sums and best-server choice.
//!
//! Sums are done in mW with `f64` (never in dB, never in `f32`). The summation order is the
//! order of the input slice, which callers keep fixed (by ray kind, then index) so the result
//! does not depend on thread scheduling.

/// Power reported where no signal exists at all (for example no router). Far below any
/// sensitivity, and representable in `f32`.
pub const NO_SIGNAL_DBM: f64 = -200.0;

/// Rays weaker than this are discarded before summing (dBm).
pub const MIN_RAY_DBM: f64 = -110.0;
/// At most this many rays contribute to one cell and router; the strongest are kept.
pub const MAX_RAYS: usize = 64;

/// Converts dBm to milliwatts.
pub fn dbm_to_mw(dbm: f64) -> f64 {
    10f64.powf(dbm / 10.0)
}

/// Converts milliwatts to dBm. Zero or negative power maps to [`NO_SIGNAL_DBM`].
pub fn mw_to_dbm(mw: f64) -> f64 {
    if mw > 0.0 {
        (10.0 * mw.log10()).max(NO_SIGNAL_DBM)
    } else {
        NO_SIGNAL_DBM
    }
}

/// Incoherent sum of several powers given in dBm (summed in mW, in slice order).
pub fn sum_dbm(values: &[f64]) -> f64 {
    let mw: f64 = values.iter().map(|&v| dbm_to_mw(v)).sum();
    mw_to_dbm(mw)
}

/// Incoherent sum of the rays of one router at one cell. Rays below [`MIN_RAY_DBM`] (and NaN)
/// are dropped; when more than [`MAX_RAYS`] remain, the strongest are kept (ties: lowest index).
/// The surviving rays are summed in their input order, so the result is deterministic.
/// Returns [`NO_SIGNAL_DBM`] when nothing survives.
pub fn combine_rays(rays: &[f64]) -> f64 {
    let mut keep: Vec<usize> = (0..rays.len())
        .filter(|&i| rays[i] >= MIN_RAY_DBM)
        .collect();
    if keep.len() > MAX_RAYS {
        keep.sort_by(|&a, &b| rays[b].total_cmp(&rays[a]).then(a.cmp(&b)));
        keep.truncate(MAX_RAYS);
        keep.sort_unstable();
    }
    let mw: f64 = keep.iter().map(|&i| dbm_to_mw(rays[i])).sum();
    mw_to_dbm(mw)
}

/// Picks the strongest value. Ties go to the lowest index; NaN is ignored.
/// Returns `(index, value)`, or `None` when the iterator has no usable value.
pub fn best_server(powers: impl IntoIterator<Item = f64>) -> Option<(usize, f64)> {
    let mut best: Option<(usize, f64)> = None;
    for (i, p) in powers.into_iter().enumerate() {
        if p.is_nan() {
            continue;
        }
        match best {
            Some((_, b)) if p <= b => {}
            _ => best = Some((i, p)),
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mw_round_trip() {
        for dbm in [-90.0, -31.2, 0.0, 20.0] {
            assert!((mw_to_dbm(dbm_to_mw(dbm)) - dbm).abs() < 1e-9);
        }
    }

    #[test]
    fn two_equal_powers_add_3_db() {
        let s = sum_dbm(&[-50.0, -50.0]);
        assert!((s - (-50.0 + 10.0 * 2f64.log10())).abs() < 1e-9);
    }

    #[test]
    fn combine_drops_weak_rays_and_caps_the_count() {
        assert_eq!(combine_rays(&[-120.0, f64::NAN]), NO_SIGNAL_DBM);
        assert!((combine_rays(&[-50.0, -120.0]) - (-50.0)).abs() < 1e-9);
        let many = vec![-60.0; MAX_RAYS + 10];
        let expect = -60.0 + 10.0 * (MAX_RAYS as f64).log10();
        assert!((combine_rays(&many) - expect).abs() < 1e-9);
        let mut mixed = vec![-90.0; MAX_RAYS];
        mixed.push(-50.0);
        let c = combine_rays(&mixed);
        assert!(c > -50.0 && c < -49.0, "{c}");
    }

    #[test]
    fn empty_sum_is_no_signal() {
        assert_eq!(sum_dbm(&[]), NO_SIGNAL_DBM);
    }

    #[test]
    fn ties_go_to_lowest_index_and_nan_is_skipped() {
        assert_eq!(best_server([-60.0, -50.0, -50.0]), Some((1, -50.0)));
        assert_eq!(best_server([f64::NAN, -70.0]), Some((1, -70.0)));
        assert_eq!(best_server(std::iter::empty()), None);
    }
}
