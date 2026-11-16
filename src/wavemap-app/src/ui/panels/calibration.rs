//! Calibration panel: import of the measurement CSV, the table of measurements with the rejected
//! rows, start / cancel of the fit, the before / after comparison in plain words and the
//! apply / discard choice. The fit itself lives in `wavemap_sim::calibration`.

use eframe::egui::{self, CollapsingHeader, ProgressBar, RichText, Ui};
use wavemap_core::{Band, Project};
use wavemap_sim::calibration::objective::Param;
use wavemap_sim::calibration::{BandFit, BandOutcome, MIN_MEASUREMENTS, Stats};

use crate::calib::CalibRunner;
use crate::i18n::t;
use crate::jobs::fill;
use crate::ui::panels::results::warn;

/// Height of a row of the measurement table (points).
const ROW_H: f32 = 18.0;

/// What the user asked for in the panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CalibAction {
    /// Pick and import a CSV file.
    Import,
    /// Forget the measurements.
    Remove,
    /// Start the fit.
    Start,
    /// Cancel the running fit.
    Cancel,
    /// Write the calibrated parameters into the project.
    Apply,
    /// Drop the fit.
    Discard,
}

/// Localised band name.
pub fn band_name(band: Band) -> String {
    t(match band {
        Band::Ghz2_4 => "sim.band.2_4",
        Band::Ghz5 => "sim.band.5",
    })
}

/// Shows the panel. Returns the action requested, if any.
pub fn show(ui: &mut Ui, runner: &CalibRunner, project: &Project) -> Option<CalibAction> {
    let mut action = None;
    ui.heading(t("calib.title"));
    ui.label(RichText::new(t("calib.intro")).small());
    ui.add_space(4.0);

    let running = runner.is_running();
    ui.horizontal_wrapped(|ui| {
        ui.add_enabled_ui(!running, |ui| {
            if ui.button(t("calib.import")).clicked() {
                action = Some(CalibAction::Import);
            }
            if runner.loaded.is_some() && ui.button(t("calib.remove")).clicked() {
                action = Some(CalibAction::Remove);
            }
        });
    });
    let Some(loaded) = &runner.loaded else {
        return action;
    };
    let set = &loaded.set;
    ui.label(fill(
        &t("calib.loaded"),
        &[
            ("file", loaded.file.clone()),
            ("ok", set.accepted.len().to_string()),
            ("bad", set.rejected.len().to_string()),
        ],
    ));
    for band in Band::ALL {
        let n = set.count(band);
        if n == 0 {
            continue;
        }
        let vals = [("band", band_name(band)), ("n", n.to_string())];
        if n < MIN_MEASUREMENTS {
            ui.label(RichText::new(fill(&t("calib.too_few"), &vals)).color(warn(ui)));
        } else {
            ui.label(fill(&t("calib.count_band"), &vals));
        }
    }
    if !set.rejected.is_empty() {
        CollapsingHeader::new(RichText::new(t("calib.rejected")).color(warn(ui)))
            .id_salt("calib_rejected")
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("calib_rejected_rows")
                    .max_height(160.0)
                    .show_rows(ui, ROW_H, set.rejected.len(), |ui, range| {
                        for r in &set.rejected[range] {
                            ui.label(fill(
                                &t("calib.row_line"),
                                &[
                                    ("line", r.line.to_string()),
                                    ("reason", t(r.problem.i18n_key())),
                                ],
                            ));
                        }
                    });
            });
    }
    measurement_table(ui, runner, project);
    ui.add_space(4.0);

    let can_fit = Band::ALL
        .into_iter()
        .any(|b| set.count(b) >= MIN_MEASUREMENTS);
    if running {
        ui.horizontal(|ui| {
            ui.add(ProgressBar::new(runner.progress()).show_percentage());
            if ui.button(t("calib.cancel")).clicked() {
                action = Some(CalibAction::Cancel);
            }
        });
        ui.label(t("calib.running"));
    } else {
        ui.add_enabled_ui(can_fit, |ui| {
            if ui.button(t("calib.start")).clicked() {
                action = Some(CalibAction::Start);
            }
        });
    }

    let Some(done) = &runner.done else {
        return action;
    };
    ui.separator();
    let stale = runner.is_stale(project);
    for (band, outcome) in &done.calibration.bands {
        ui.label(RichText::new(fill(&t("calib.result"), &[("band", band_name(*band))])).strong());
        match outcome {
            BandOutcome::TooFew { count } => {
                ui.label(
                    RichText::new(fill(
                        &t("calib.too_few"),
                        &[("band", band_name(*band)), ("n", count.to_string())],
                    ))
                    .color(warn(ui)),
                );
            }
            BandOutcome::Fitted(fit) => band_report(ui, *band, fit),
        }
        ui.add_space(4.0);
    }
    ui.label(RichText::new(t("calib.markers_note")).small());
    ui.label(RichText::new(t("calib.disclaimer")).small().italics());
    if stale {
        ui.label(RichText::new(t("calib.stale")).color(warn(ui)));
    }
    ui.horizontal_wrapped(|ui| {
        ui.add_enabled_ui(!stale && done.calibration.has_fit(), |ui| {
            if ui.button(t("calib.apply")).clicked() {
                action = Some(CalibAction::Apply);
            }
        });
        if ui.button(t("calib.discard")).clicked() {
            action = Some(CalibAction::Discard);
        }
    });
    action
}

fn db(v: f64) -> String {
    format!("{v:.1} dB")
}

fn signed_db(v: f64) -> String {
    format!("{v:+.1} dB")
}

/// Before / after comparison of one band, in plain words first and as a table below.
fn band_report(ui: &mut Ui, band: Band, fit: &BandFit) {
    let r = &fit.report;
    let (before, after) = (r.before.validation, r.after.validation);
    ui.label(fill(
        &t("calib.summary"),
        &[("before", db(before.rmse_db)), ("after", db(after.rmse_db))],
    ));
    if after.rmse_db >= before.rmse_db {
        ui.label(RichText::new(t("calib.no_gain")).color(warn(ui)));
    }
    let row = |ui: &mut Ui, key: &str, hint: &str, f: &dyn Fn(&Stats) -> String| {
        ui.label(t(key)).on_hover_text(t(hint));
        for s in [
            r.before.training,
            r.after.training,
            r.before.validation,
            r.after.validation,
        ] {
            ui.label(f(&s));
        }
        ui.end_row();
    };
    egui::Grid::new(("calib_report", band.index()))
        .num_columns(5)
        .striped(true)
        .show(ui, |ui| {
            ui.label("");
            ui.label(t("calib.set.training"))
                .on_hover_text(t("calib.set.training.hint"));
            ui.label("");
            ui.label(t("calib.set.validation"))
                .on_hover_text(t("calib.set.validation.hint"));
            ui.label("");
            ui.end_row();
            ui.label("");
            for _ in 0..2 {
                ui.label(RichText::new(t("calib.before")).small());
                ui.label(RichText::new(t("calib.after")).small());
            }
            ui.end_row();
            row(ui, "calib.err.rmse", "calib.err.rmse.hint", &|s| {
                db(s.rmse_db)
            });
            row(ui, "calib.err.mae", "calib.err.mae.hint", &|s| db(s.mae_db));
            row(ui, "calib.err.bias", "calib.err.bias.hint", &|s| {
                signed_db(s.bias_db)
            });
            row(ui, "calib.err.max", "calib.err.max.hint", &|s| {
                db(s.max_abs_db)
            });
            row(ui, "calib.count", "calib.count.hint", &|s| {
                s.count.to_string()
            });
        });
    CollapsingHeader::new(t("calib.params"))
        .id_salt(("calib_params", band.index()))
        .show(ui, |ui| {
            egui::Grid::new(("calib_params_grid", band.index()))
                .num_columns(3)
                .show(ui, |ui| {
                    ui.label("");
                    ui.label(RichText::new(t("calib.before")).small());
                    ui.label(RichText::new(t("calib.after")).small());
                    ui.end_row();
                    for ((p, b), a) in fit.params.iter().zip(&fit.before).zip(&fit.after) {
                        match p {
                            Param::Exponent => {
                                ui.label(t(p.i18n_key()))
                                    .on_hover_text(t("calib.param.exponent.hint"));
                                ui.label(format!("{b:.2}"));
                                ui.label(format!("{a:.2}"));
                            }
                            Param::Attenuation(_) => {
                                ui.label(fill(
                                    &t("calib.param.material"),
                                    &[("material", t(p.i18n_key()))],
                                ));
                                ui.label(format!("{b:.2}"));
                                ui.label(format!("{a:.2}"));
                            }
                        }
                        ui.end_row();
                    }
                });
            ui.label(RichText::new(t("calib.params.untouched")).small());
        });
}

/// Table of the accepted measurements, with the model predictions once a fit exists.
fn measurement_table(ui: &mut Ui, runner: &CalibRunner, project: &Project) {
    let Some(loaded) = &runner.loaded else {
        return;
    };
    let done = runner.done.as_ref();
    let set = done.map_or(&loaded.set, |d| &d.set);
    // Prediction (before, after, training) of each measurement, when fitted.
    let mut pred: Vec<Option<(f64, f64, bool)>> = vec![None; set.accepted.len()];
    if let Some(d) = done {
        for (_, o) in &d.calibration.bands {
            if let BandOutcome::Fitted(fit) = o {
                for p in &fit.points {
                    if let Some(slot) = pred.get_mut(p.measurement) {
                        *slot = Some((p.before_dbm, p.after_dbm, p.training));
                    }
                }
            }
        }
    }
    CollapsingHeader::new(t("calib.measurements"))
        .id_salt("calib_measurements")
        .show(ui, |ui| {
            let cols = if done.is_some() { 7 } else { 5 };
            egui::ScrollArea::both()
                .id_salt("calib_measurement_rows")
                .max_height(220.0)
                .show_rows(ui, ROW_H, set.accepted.len() + 1, |ui, range| {
                    egui::Grid::new("calib_measurement_grid")
                        .num_columns(cols)
                        .striped(true)
                        .show(ui, |ui| {
                            for i in range {
                                if i == 0 {
                                    for key in
                                        ["calib.col.line", "calib.col.floor", "calib.col.pos"]
                                    {
                                        ui.label(RichText::new(t(key)).strong());
                                    }
                                    ui.label(RichText::new(t("calib.col.band")).strong());
                                    ui.label(RichText::new(t("calib.col.measured")).strong());
                                    if done.is_some() {
                                        ui.label(RichText::new(t("calib.col.before")).strong());
                                        ui.label(RichText::new(t("calib.col.after")).strong());
                                    }
                                    ui.end_row();
                                    continue;
                                }
                                let m = &set.accepted[i - 1];
                                ui.label(m.line.to_string());
                                ui.label(
                                    project
                                        .floor(m.floor)
                                        .map_or("-".into(), |f| f.name.clone()),
                                );
                                ui.label(format!("{:.2}, {:.2}", m.position.x, m.position.y));
                                ui.label(band_name(m.band));
                                ui.label(format!("{:.1}", m.dbm));
                                if done.is_some() {
                                    match pred[i - 1] {
                                        Some((b, a, training)) => {
                                            ui.label(format!("{b:.1}"));
                                            let txt = format!("{a:.1}");
                                            if training {
                                                ui.label(txt);
                                            } else {
                                                ui.label(RichText::new(txt).italics())
                                                    .on_hover_text(t("calib.set.validation.hint"));
                                            }
                                        }
                                        None => {
                                            ui.label("-");
                                            ui.label("-");
                                        }
                                    }
                                }
                                ui.end_row();
                            }
                        });
                });
        });
}
