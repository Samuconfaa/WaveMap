//! Results panel: what is shown (floor, band, view), the reading parameters (dead-zone
//! threshold, device sensitivity, resolution), coverage statistics, the accuracy disclaimer and
//! the export buttons.
//!
//! The accuracy disclaimer is always visible here (T61). Threshold and sensitivity only change
//! how the stored result is read, so moving them never asks for a new simulation (T36).

use eframe::egui::{self, Color32, ComboBox, RichText, Slider, Ui};
use wavemap_core::settings::{MAX_GRID_M, MIN_GRID_M, POWER_LEVEL_RANGE_DBM};
use wavemap_core::{Band, FloorId};

use crate::i18n::t;
use crate::jobs::{SimRunner, fill, quality_message};
use crate::results::{ResultView, ScaleMode};
use crate::state::{AppState, Selection};

/// Coalescing keys of the settings edited here (distinct from the per-entity keys).
const KEY_THRESHOLD: u64 = u64::MAX - 1;
const KEY_SENSITIVITY: u64 = u64::MAX - 2;

/// What the user asked for in the panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResultsAction {
    /// Run the simulation of the shown floor and band.
    Simulate,
    /// Save the PNG of the canvas (screenshot with legend).
    ExportPng,
    /// Save the simple PNG (map and colour bar, no text).
    ExportPngSimple,
    /// Save the result as JSON.
    ExportJson,
}

/// Warning text colour on a dark panel (contrast 8.6:1 on the default dark fill).
const WARN_ON_DARK: Color32 = Color32::from_rgb(220, 160, 30);
/// Warning text colour on a light panel (contrast 5.6:1 on the default light fill).
const WARN_ON_LIGHT: Color32 = Color32::from_rgb(150, 82, 0);

/// Warning text colour for the current theme: amber, readable (WCAG AA, 4.5:1) on both the
/// dark and the light panel.
pub fn warn(ui: &Ui) -> Color32 {
    if ui.visuals().dark_mode {
        WARN_ON_DARK
    } else {
        WARN_ON_LIGHT
    }
}

/// Grid sizes offered in the panel (all within the valid range).
const GRIDS_M: [f64; 6] = [0.05, 0.1, 0.25, 0.5, 0.75, 1.0];

/// Shows the panel. Returns the action requested, if any.
pub fn show(
    ui: &mut Ui,
    state: &mut AppState,
    sim: &mut SimRunner,
    band: &mut Band,
    view: &mut ResultView,
    scale_mode: &mut ScaleMode,
) -> Option<ResultsAction> {
    let mut action = None;
    ui.heading(t("results.title"));

    // Always visible: the model is an approximation (CLAUDE.md, T61).
    egui::Frame::group(ui.style())
        .fill(ui.visuals().faint_bg_color)
        .show(ui, |ui| {
            ui.label(RichText::new(t("results.disclaimer")).strong());
        });
    ui.add_space(4.0);

    // What is shown.
    let running = sim.is_running();
    egui::Grid::new("results_target")
        .num_columns(2)
        .show(ui, |ui| {
            ui.label(t("results.floor"));
            let current = state
                .floor
                .and_then(|f| state.project.floor(f))
                .map(|f| f.name.clone())
                .unwrap_or_default();
            let floors: Vec<(FloorId, String)> = state
                .project
                .floors
                .iter()
                .map(|f| (f.id, f.name.clone()))
                .collect();
            ComboBox::from_id_salt("results_floor")
                .selected_text(current)
                .show_ui(ui, |ui| {
                    for (id, name) in floors {
                        if ui.selectable_label(state.floor == Some(id), name).clicked() {
                            state.floor = Some(id);
                            state.selection = Selection::None;
                        }
                    }
                });
            ui.end_row();
            ui.label(t("sim.band"));
            ui.add_enabled_ui(!running, |ui| {
                ui.horizontal(|ui| {
                    ui.selectable_value(band, Band::Ghz2_4, t("sim.band.2_4"));
                    ui.selectable_value(band, Band::Ghz5, t("sim.band.5"));
                });
            });
            ui.end_row();
        });
    // The view list has its own rows: in the grid its label would sit in the middle.
    ui.label(t("results.view"));
    for v in ResultView::ALL {
        ui.radio_value(view, v, t(v.i18n_key()));
    }
    if *view == ResultView::Throughput {
        ui.label(RichText::new(t("results.throughput_note")).small());
    }
    if *view == ResultView::Power {
        ui.horizontal(|ui| {
            ui.label(t("results.scale"))
                .on_hover_text(t("results.scale.hint"));
            for m in ScaleMode::ALL {
                ui.selectable_value(scale_mode, m, t(m.i18n_key()));
            }
        });
    }
    ui.separator();

    // Reading parameters: no new simulation needed.
    let settings = state.project.settings.clone();
    let mut threshold = settings.dead_zone_threshold_dbm;
    ui.label(t("results.threshold"))
        .on_hover_text(t("results.threshold.hint"));
    if ui
        .add(
            Slider::new(
                &mut threshold,
                POWER_LEVEL_RANGE_DBM.0..=POWER_LEVEL_RANGE_DBM.1,
            )
            .step_by(1.0)
            .suffix(" dBm"),
        )
        .changed()
    {
        state.edit_coalesced(KEY_THRESHOLD, |p| {
            p.settings.dead_zone_threshold_dbm = threshold
        });
    }
    let mut sensitivity = settings.sensitivity_dbm;
    ui.label(t("results.sensitivity"))
        .on_hover_text(t("results.sensitivity.hint"));
    if ui
        .add(
            Slider::new(
                &mut sensitivity,
                POWER_LEVEL_RANGE_DBM.0..=POWER_LEVEL_RANGE_DBM.1,
            )
            .step_by(1.0)
            .suffix(" dBm"),
        )
        .changed()
    {
        state.edit_coalesced(KEY_SENSITIVITY, |p| {
            p.settings.sensitivity_dbm = sensitivity
        });
    }
    ui.horizontal(|ui| {
        ui.label(t("results.resolution"))
            .on_hover_text(t("results.resolution.hint"));
        let mut grid = settings.grid_m;
        ComboBox::from_id_salt("results_grid")
            .selected_text(format!("{} cm", (grid * 100.0).round()))
            .show_ui(ui, |ui| {
                for g in GRIDS_M
                    .into_iter()
                    .filter(|g| (MIN_GRID_M..=MAX_GRID_M).contains(g))
                {
                    ui.selectable_value(&mut grid, g, format!("{} cm", (g * 100.0).round()));
                }
            });
        if grid != settings.grid_m {
            state.edit(|p| p.settings.grid_m = grid);
        }
    });
    ui.separator();

    // Statistics of the shown result.
    let floor = state.floor;
    match sim.result_mut(floor, *band) {
        None => {
            ui.label(RichText::new(t("results.none")).italics());
        }
        Some(f) => {
            if f.is_stale() {
                ui.label(RichText::new(t("sim.stale")).color(warn(ui)));
            }
            let (msg, degraded) = quality_message(&f.quality);
            if degraded {
                ui.label(RichText::new(msg).color(warn(ui)))
                    .on_hover_text(t("sim.quality.hint"));
            } else {
                ui.label(msg);
            }
            match f.stats(&state.project) {
                Some(s) => {
                    egui::Grid::new("results_stats")
                        .num_columns(2)
                        .show(ui, |ui| {
                            ui.label(t("results.stats.coverage"));
                            ui.label(format!("{:.0}%", s.covered_fraction * 100.0));
                            ui.end_row();
                            ui.label(t("results.stats.median"));
                            ui.label(s.median_dbm.map_or("-".into(), |v| format!("{v:.0} dBm")));
                            ui.end_row();
                            ui.label(t("results.stats.mbps"))
                                .on_hover_text(t("results.throughput_note"));
                            ui.label(s.mean_mbps.map_or("-".into(), |v| format!("{v:.0} Mbps")));
                            ui.end_row();
                        });
                    ui.label(
                        RichText::new(fill(
                            &t("results.stats.scope"),
                            &[("cells", s.cells.to_string())],
                        ))
                        .small(),
                    );
                }
                None => {
                    ui.label(t("results.stats.empty"));
                }
            }
        }
    }
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        let has = sim.has_result_for(floor, *band);
        if !running && ui.button(t("sim.run")).clicked() {
            action = Some(ResultsAction::Simulate);
        }
        if has && !running && ui.button(t("sim.clear")).clicked() {
            sim.clear(floor, *band);
        }
    });
    ui.separator();

    ui.label(RichText::new(t("results.export")).strong());
    let has = sim.has_result_for(floor, *band);
    ui.add_enabled_ui(has, |ui| {
        ui.horizontal_wrapped(|ui| {
            if ui.button(t("results.export.png")).clicked() {
                action = Some(ResultsAction::ExportPng);
            }
            if ui
                .button(t("results.export.png_simple"))
                .on_hover_text(t("results.export.png_simple.hint"))
                .clicked()
            {
                action = Some(ResultsAction::ExportPngSimple);
            }
            if ui.button(t("results.export.json")).clicked() {
                action = Some(ResultsAction::ExportJson);
            }
        });
    });
    action
}

#[cfg(test)]
mod a11y_tests {
    use super::*;

    /// WCAG 2.x relative luminance of an sRGB colour.
    fn luminance(c: Color32) -> f64 {
        let lin = |v: u8| {
            let v = f64::from(v) / 255.0;
            if v <= 0.040_45 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * lin(c.r()) + 0.7152 * lin(c.g()) + 0.0722 * lin(c.b())
    }

    fn contrast(a: Color32, b: Color32) -> f64 {
        let (la, lb) = (luminance(a), luminance(b));
        (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
    }

    #[test]
    fn warning_text_is_readable_on_both_themes() {
        for (visuals, warn) in [
            (egui::Visuals::dark(), WARN_ON_DARK),
            (egui::Visuals::light(), WARN_ON_LIGHT),
        ] {
            for bg in [
                visuals.panel_fill,
                visuals.window_fill,
                visuals.extreme_bg_color,
            ] {
                let c = contrast(warn, bg);
                assert!(c >= 4.5, "contrast {c:.2} on {bg:?}");
            }
            // Normal text passes too (sanity check of the formula).
            assert!(contrast(visuals.text_color(), visuals.panel_fill) >= 4.5);
        }
    }
}
