//! Presentation of a simulation result: what to show (power, throughput, serving router), the
//! colour scale and its ticks, the image of the grid and the dead-zone areas. Pure functions,
//! tested without a window; the numbers themselves come from `wavemap-sim`.

use eframe::egui::{Color32, ColorImage};
use glam::DVec2;
use wavemap_sim::{FloorResult, NO_ROUTER};

use crate::ui::colormap::{color_at, router_color};

/// What the heatmap shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ResultView {
    /// Received power of the best router (dBm).
    #[default]
    Power,
    /// Estimated throughput (Mbps).
    Throughput,
    /// Which router serves each point.
    Router,
}

impl ResultView {
    /// Every view, in menu order.
    pub const ALL: [Self; 3] = [Self::Power, Self::Throughput, Self::Router];

    /// i18n key of the name.
    pub fn i18n_key(self) -> &'static str {
        match self {
            Self::Power => "results.view.power",
            Self::Throughput => "results.view.throughput",
            Self::Router => "results.view.router",
        }
    }
}

/// How the power colours are spread.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ScaleMode {
    /// Same colours in every run (−90…−20 dBm): results can be compared at a glance.
    #[default]
    Fixed,
    /// Colours spread over the values of this floor: small differences become visible.
    Fitted,
}

impl ScaleMode {
    /// Every mode, in menu order.
    pub const ALL: [Self; 2] = [Self::Fixed, Self::Fitted];

    /// i18n key of the name.
    pub fn i18n_key(self) -> &'static str {
        match self {
            Self::Fixed => "results.scale.fixed",
            Self::Fitted => "results.scale.fitted",
        }
    }
}

/// Fixed power scale, so colours mean the same in every run: from the edge of usable signal
/// to "very strong". The top is −20 dBm because a router in the same room often gives −20 to
/// −35 dBm: with a lower top the whole room had the same colour (D1, it-15).
pub const POWER_MIN_DBM: f32 = -90.0;
/// Top of the power scale.
pub const POWER_MAX_DBM: f32 = -20.0;
/// Smallest width of the fitted scale (dB): narrower would turn noise-level differences into
/// strong colour changes.
pub const FITTED_MIN_SPAN_DB: f32 = 20.0;

/// A linear colour scale.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Scale {
    /// Value at the bottom colour.
    pub min: f32,
    /// Value at the top colour.
    pub max: f32,
    /// Distance between ticks.
    pub step: f32,
}

impl Scale {
    /// Position of `v` on the scale, in `[0, 1]`.
    pub fn t(&self, v: f32) -> f32 {
        ((v - self.min) / (self.max - self.min)).clamp(0.0, 1.0)
    }

    /// Tick values from `min` to `max` included.
    pub fn ticks(&self) -> Vec<f32> {
        let n = ((self.max - self.min) / self.step).round() as usize;
        (0..=n).map(|i| self.min + self.step * i as f32).collect()
    }
}

/// The power scale.
pub fn power_scale() -> Scale {
    Scale {
        min: POWER_MIN_DBM,
        max: POWER_MAX_DBM,
        step: 10.0,
    }
}

/// Power scale fitted to the served cells marked in `indoor` (all served cells when none is
/// indoor): ends rounded outwards to multiples of 5 dB, at least [`FITTED_MIN_SPAN_DB`] wide
/// (widened downwards), ticks every 5 dB up to a 30 dB span, else every 10 dB. Falls back to
/// the fixed scale when no cell is served.
pub fn fitted_power_scale(result: &FloorResult, indoor: &[bool]) -> Scale {
    let served = |i: usize| result.best_router[i] != NO_ROUTER && result.power_dbm[i].is_finite();
    let pick = |inside: bool| {
        (0..result.power_dbm.len())
            .filter(|&i| served(i) && (!inside || indoor.get(i).copied().unwrap_or(false)))
            .map(|i| result.power_dbm[i])
            .fold(None, |acc: Option<(f32, f32)>, v| {
                Some(acc.map_or((v, v), |(lo, hi)| (lo.min(v), hi.max(v))))
            })
    };
    let Some((lo, hi)) = pick(true).or_else(|| pick(false)) else {
        return power_scale();
    };
    let max = (hi / 5.0).ceil() * 5.0;
    let min = ((lo / 5.0).floor() * 5.0).min(max - FITTED_MIN_SPAN_DB);
    let step = if max - min <= 30.0 { 5.0 } else { 10.0 };
    // Keep whole steps so the last tick sits on `max`.
    let min = max - ((max - min) / step).ceil() * step;
    Scale { min, max, step }
}

/// Smallest "round" value (1, 2 or 5 times a power of ten) not below `v`.
pub fn nice_ceil(v: f32) -> f32 {
    if v.is_nan() || v <= 0.0 {
        return 1.0;
    }
    let p = 10f32.powf(v.log10().floor());
    [1.0, 2.0, 5.0, 10.0]
        .into_iter()
        .map(|m| m * p)
        .find(|&x| x >= v * 0.9999)
        .unwrap_or(10.0 * p)
}

/// Throughput scale from 0 to the first tick at or above the best cell (at least 10 Mbps),
/// with ticks every 1, 2 or 5 times a power of ten (about 5 ticks).
pub fn throughput_scale(mbps: &[f32]) -> Scale {
    let top = mbps.iter().copied().fold(0.0f32, f32::max).max(10.0);
    let step = nice_ceil(top / 5.0);
    Scale {
        min: 0.0,
        max: (top / step).ceil() * step,
        step,
    }
}

/// Image of `result` for `view`. Image row 0 is the top, i.e. the highest `y` of the plan, so
/// the rows of the grid are flipped. Cells no router reaches are black in every view.
pub fn heat_image(
    result: &FloorResult,
    view: ResultView,
    mbps: &[f32],
    scale: &Scale,
) -> ColorImage {
    let mut pixels = Vec::with_capacity(result.cols * result.rows);
    for row in (0..result.rows).rev() {
        for col in 0..result.cols {
            let i = result.index(col, row);
            let r = result.best_router[i];
            pixels.push(if r == NO_ROUTER {
                Color32::BLACK
            } else {
                match view {
                    ResultView::Power => color_at(scale.t(result.power_dbm[i])),
                    ResultView::Throughput => {
                        color_at(scale.t(mbps.get(i).copied().unwrap_or(0.0)))
                    }
                    ResultView::Router => router_color(usize::from(r)),
                }
            });
        }
    }
    ColorImage::new([result.cols, result.rows], pixels)
}

/// Dead-zone areas as world rectangles `(min, max)`: one per run of consecutive dead cells in a
/// row, so the hatching costs one quad per run instead of one per cell.
pub fn dead_runs(result: &FloorResult, dead: &[bool]) -> Vec<(DVec2, DVec2)> {
    let mut out = Vec::new();
    for row in 0..result.rows {
        let mut col = 0;
        while col < result.cols {
            if !dead[result.index(col, row)] {
                col += 1;
                continue;
            }
            let start = col;
            while col < result.cols && dead[result.index(col, row)] {
                col += 1;
            }
            let lo = result.origin + DVec2::new(start as f64, row as f64) * result.cell_m;
            let hi = result.origin + DVec2::new(col as f64, (row + 1) as f64) * result.cell_m;
            out.push((lo, hi));
        }
    }
    out
}

/// Side of the hatching tile in pixels.
pub const HATCH_TILE_PX: usize = 8;

/// Repeating tile of the dead-zone hatching: a diagonal white line with a dark edge, readable
/// on every colour of the scale and without colour (spec F4.3).
pub fn hatch_tile() -> ColorImage {
    let n = HATCH_TILE_PX;
    let mut pixels = vec![Color32::TRANSPARENT; n * n];
    for y in 0..n {
        for x in 0..n {
            let d = (x + y) % n;
            pixels[y * n + x] = match d {
                0 => Color32::from_rgba_unmultiplied(255, 255, 255, 210),
                1 | 7 => Color32::from_rgba_unmultiplied(0, 0, 0, 150),
                _ => Color32::TRANSPARENT,
            };
        }
    }
    ColorImage::new([n, n], pixels)
}

/// Text of a value on the legend.
pub fn format_value(view: ResultView, v: f32) -> String {
    match view {
        ResultView::Power => format!("{v:.0}"),
        ResultView::Throughput if v >= 10.0 || v == 0.0 => format!("{v:.0}"),
        ResultView::Throughput => format!("{v:.1}"),
        ResultView::Router => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wavemap_core::{Band, FloorId};

    fn grid(power: &[f32], best: &[u16], cols: usize) -> FloorResult {
        FloorResult {
            floor: FloorId(1),
            band: Band::Ghz5,
            origin: DVec2::new(1.0, 2.0),
            cell_m: 0.5,
            cols,
            rows: power.len() / cols,
            power_dbm: power.to_vec(),
            best_router: best.to_vec(),
        }
    }

    #[test]
    fn nice_values() {
        assert_eq!(nice_ceil(7.0), 10.0);
        assert_eq!(nice_ceil(10.0), 10.0);
        assert_eq!(nice_ceil(130.0), 200.0);
        assert_eq!(nice_ceil(1201.0), 2000.0);
        assert_eq!(nice_ceil(0.0), 1.0);
        let s = throughput_scale(&[0.0, 380.0]);
        assert_eq!((s.min, s.max, s.step), (0.0, 400.0, 100.0));
        assert_eq!(s.ticks(), vec![0.0, 100.0, 200.0, 300.0, 400.0]);
        // 3124 Mbps (ax 4x4 at 160 MHz): ticks of 1000 up to 4000, not 5000.
        let s = throughput_scale(&[3124.0]);
        assert_eq!((s.max, s.step), (4000.0, 1000.0));
        assert_eq!(throughput_scale(&[]).max, 10.0);
        assert_eq!(power_scale().ticks().len(), 8);
    }

    #[test]
    fn t69_fitted_scale_covers_the_indoor_cells_with_round_ends() {
        // Indoor cells from -33.2 to -21.4 dBm; an outdoor cell at -60 and an unserved one.
        let r = grid(
            &[-21.4, -33.2, -27.0, -60.0, -90.0, -25.0],
            &[0, 0, 0, 0, NO_ROUTER, 0],
            3,
        );
        let indoor = [true, true, true, false, true, true];
        let s = fitted_power_scale(&r, &indoor);
        // -33.2 -> -35, -21.4 -> -20; span 15 < 20 -> widened down to -40.
        assert_eq!((s.min, s.max, s.step), (-40.0, -20.0, 5.0));
        assert!(s.ticks().iter().all(|t| t % 5.0 == 0.0));
        // No indoor cell: every served cell counts.
        let s = fitted_power_scale(&r, &[false; 6]);
        assert_eq!((s.min, s.max, s.step), (-60.0, -20.0, 10.0));
        // Nothing served: the fixed scale.
        let none = grid(&[-50.0; 2], &[NO_ROUTER; 2], 2);
        assert_eq!(fitted_power_scale(&none, &[true; 2]), power_scale());
    }

    #[test]
    fn t69_fixed_scale_reaches_minus_20_dbm() {
        let s = power_scale();
        assert_eq!((s.min, s.max, s.step), (-90.0, -20.0, 10.0));
    }

    #[test]
    fn image_is_flipped_and_unserved_cells_are_black() {
        // Row 0 (bottom): weak, unserved. Row 1 (top): strong, strong.
        let r = grid(&[-90.0, -50.0, -20.0, -20.0], &[0, NO_ROUTER, 1, 0], 2);
        let img = heat_image(&r, ResultView::Power, &[], &power_scale());
        assert_eq!(img.size, [2, 2]);
        assert_eq!(img.pixels[0], color_at(1.0), "top-left is the top row");
        assert_eq!(img.pixels[2], color_at(0.0));
        assert_eq!(img.pixels[3], Color32::BLACK);
        let routers = heat_image(&r, ResultView::Router, &[], &power_scale());
        assert_eq!(routers.pixels[0], router_color(1));
        assert_eq!(routers.pixels[1], router_color(0));
    }

    #[test]
    fn dead_runs_merge_consecutive_cells() {
        let r = grid(&[0.0; 8], &[0; 8], 4);
        let dead = [true, true, false, true, false, false, false, false];
        let runs = dead_runs(&r, &dead);
        assert_eq!(
            runs,
            vec![
                (DVec2::new(1.0, 2.0), DVec2::new(2.0, 2.5)),
                (DVec2::new(2.5, 2.0), DVec2::new(3.0, 2.5)),
            ]
        );
    }

    #[test]
    fn hatch_tile_has_lines_and_gaps() {
        let tile = hatch_tile();
        let opaque = tile.pixels.iter().filter(|p| p.a() > 0).count();
        assert!(opaque > 0 && opaque < tile.pixels.len() / 2);
    }
}
