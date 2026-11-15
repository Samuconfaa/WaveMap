//! Dead zones and coverage statistics, computed from a stored [`FloorResult`]: changing the
//! threshold never needs a new simulation (spec F4.3, T35, T36).

use wavemap_core::rooms::{DetectedRoom, room_at};

use crate::model_trait::{FloorResult, NO_ROUTER};

/// True for every cell whose best-server power is below `threshold_dbm`, or that no router
/// reaches.
pub fn dead_zone_mask(result: &FloorResult, threshold_dbm: f64) -> Vec<bool> {
    result
        .power_dbm
        .iter()
        .zip(&result.best_router)
        // NaN counts as dead: `>=` is false for it.
        .map(|(&p, &r)| {
            r == NO_ROUTER
                || f64::from(p)
                    .partial_cmp(&threshold_dbm)
                    .is_none_or(|o| o.is_lt())
        })
        .collect()
}

/// True for cells whose centre lies inside a room. With no closed room every cell counts, so
/// a plan still being drawn has statistics too.
pub fn indoor_mask(result: &FloorResult, rooms: &[DetectedRoom]) -> Vec<bool> {
    let mut mask = vec![rooms.is_empty(); result.cols * result.rows];
    if rooms.is_empty() {
        return mask;
    }
    for row in 0..result.rows {
        for col in 0..result.cols {
            mask[result.index(col, row)] = room_at(rooms, result.cell_center(col, row)).is_some();
        }
    }
    mask
}

/// Summary of a result over the cells of a mask.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CoverageStats {
    /// Cells counted.
    pub cells: usize,
    /// Share of counted cells at or above the threshold, in `[0, 1]`.
    pub covered_fraction: f64,
    /// Median best-server power of the served cells (dBm), if any.
    pub median_dbm: Option<f64>,
    /// Mean throughput over all counted cells (Mbps), if a throughput grid was given.
    pub mean_mbps: Option<f64>,
}

/// Statistics over the cells where `inside` is true. `mbps` (same layout as the result) is
/// optional. Returns `None` when no cell is counted.
pub fn coverage_stats(
    result: &FloorResult,
    inside: &[bool],
    threshold_dbm: f64,
    mbps: Option<&[f32]>,
) -> Option<CoverageStats> {
    let dead = dead_zone_mask(result, threshold_dbm);
    let mut cells = 0usize;
    let mut covered = 0usize;
    let mut served = Vec::new();
    let mut mbps_sum = 0.0f64;
    for (i, &is_dead) in dead.iter().enumerate() {
        if !inside.get(i).copied().unwrap_or(false) {
            continue;
        }
        cells += 1;
        if !is_dead {
            covered += 1;
        }
        if result.best_router[i] != NO_ROUTER {
            served.push(f64::from(result.power_dbm[i]));
        }
        if let Some(m) = mbps.and_then(|m| m.get(i)) {
            mbps_sum += f64::from(*m);
        }
    }
    if cells == 0 {
        return None;
    }
    served.sort_by(f64::total_cmp);
    let median_dbm = match served.len() {
        0 => None,
        n if n % 2 == 1 => Some(served[n / 2]),
        n => Some((served[n / 2 - 1] + served[n / 2]) / 2.0),
    };
    Some(CoverageStats {
        cells,
        covered_fraction: covered as f64 / cells as f64,
        median_dbm,
        mean_mbps: mbps.map(|_| mbps_sum / cells as f64),
    })
}
