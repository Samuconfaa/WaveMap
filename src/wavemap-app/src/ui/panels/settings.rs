//! Advanced parameters (shown only in advanced mode, T63): path-loss exponent, reflection and
//! diffraction orders, time budget, receiver, MAC efficiency and the throughput table.
//!
//! Every value is edited inside its documented range (see `SimSettings` and
//! `ThroughputTable`), so the project stays valid. The throughput table is shown read-only and
//! can be replaced by a JSON file (same format as `tables.throughput` in the project file,
//! `docs/api-notes.md` section 4); an invalid file is rejected with its reason (T34).

use std::path::Path;

use eframe::egui::{self, DragValue, RichText, Ui};
use wavemap_core::persistence::schema::ThroughputV2;
use wavemap_core::{Band, ThroughputTable, WifiStandard};

use crate::i18n::t;
use crate::state::{AppState, UserError};

const KEY_BASE: u64 = u64::MAX - 100;

/// What the panel asks the app to do with files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsAction {
    /// Pick a JSON file and use it as throughput table.
    ImportTable,
    /// Save the throughput table as JSON.
    ExportTable,
}

/// A numeric field of the grid.
struct Field<'a> {
    label: &'a str,
    key: u64,
    value: f64,
    range: std::ops::RangeInclusive<f64>,
    speed: f64,
}

fn number(
    ui: &mut Ui,
    state: &mut AppState,
    f: Field<'_>,
    set: impl FnOnce(&mut wavemap_core::Project, f64),
) {
    let Field {
        label,
        key: field,
        value,
        range,
        speed,
    } = f;
    ui.label(label);
    let mut v = value;
    if ui
        .add(
            DragValue::new(&mut v)
                .range(range)
                .speed(speed)
                .max_decimals(2),
        )
        .changed()
    {
        state.edit_coalesced(KEY_BASE + field, |p| set(p, v));
    }
    ui.end_row();
}

/// Shows the advanced parameters. Call it only in advanced mode.
pub fn show(ui: &mut Ui, state: &mut AppState) -> Option<SettingsAction> {
    let mut action = None;
    egui::CollapsingHeader::new(RichText::new(t("settings.title")).strong())
        .default_open(false)
        .show(ui, |ui| {
            let s = state.project.settings.clone();
            egui::Grid::new("advanced_settings")
                .num_columns(2)
                .show(ui, |ui| {
                    for (i, band, key) in [
                        (0, Band::Ghz2_4, "settings.exponent.2_4"),
                        (1, Band::Ghz5, "settings.exponent.5"),
                    ] {
                        number(
                            ui,
                            state,
                            Field {
                                label: &t(key),
                                key: i,
                                value: s.path_loss_exponent.get(band),
                                range: 1.5..=4.0,
                                speed: 0.01,
                            },
                            |p, v| p.settings.path_loss_exponent.set(band, v),
                        );
                    }
                    ui.label(t("settings.reflections"));
                    let mut r = s.max_reflection_order;
                    if ui.add(DragValue::new(&mut r).range(0..=2)).changed() {
                        state.edit(|p| p.settings.max_reflection_order = r);
                    }
                    ui.end_row();
                    ui.label(t("settings.diffraction"));
                    let mut d = s.max_diffraction_order;
                    if ui.add(DragValue::new(&mut d).range(0..=3)).changed() {
                        state.edit(|p| p.settings.max_diffraction_order = d);
                    }
                    ui.end_row();
                    number(
                        ui,
                        state,
                        Field {
                            label: &t("settings.budget"),
                            key: 2,
                            value: s.time_budget_s,
                            range: 1.0..=3600.0,
                            speed: 1.0,
                        },
                        |p, v| p.settings.time_budget_s = v,
                    );
                    number(
                        ui,
                        state,
                        Field {
                            label: &t("settings.rx_height"),
                            key: 3,
                            value: s.receiver_height_m,
                            range: 0.0..=5.0,
                            speed: 0.05,
                        },
                        |p, v| p.settings.receiver_height_m = v,
                    );
                    number(
                        ui,
                        state,
                        Field {
                            label: &t("settings.rx_gain"),
                            key: 4,
                            value: s.receiver_gain_dbi,
                            range: -10.0..=10.0,
                            speed: 0.1,
                        },
                        |p, v| p.settings.receiver_gain_dbi = v,
                    );
                    number(
                        ui,
                        state,
                        Field {
                            label: &t("settings.mac_efficiency"),
                            key: 5,
                            value: state.project.throughput.mac_efficiency,
                            range: 0.01..=1.0,
                            speed: 0.01,
                        },
                        |p, v| p.throughput.mac_efficiency = v,
                    );
                });
            ui.add_space(4.0);
            egui::CollapsingHeader::new(t("settings.table"))
                .default_open(false)
                .show(ui, |ui| {
                    table_grid(ui, &state.project.throughput);
                    ui.horizontal_wrapped(|ui| {
                        if ui.button(t("settings.table.import")).clicked() {
                            action = Some(SettingsAction::ImportTable);
                        }
                        if ui.button(t("settings.table.export")).clicked() {
                            action = Some(SettingsAction::ExportTable);
                        }
                        if ui.button(t("settings.table.reset")).clicked() {
                            state.edit(|p| p.throughput = ThroughputTable::default());
                        }
                    });
                });
        });
    action
}

fn table_grid(ui: &mut Ui, table: &ThroughputTable) {
    egui::Grid::new("throughput_table")
        .striped(true)
        .num_columns(6)
        .show(ui, |ui| {
            for h in ["MCS", "dBm", "n", "ac", "ax", "be"] {
                ui.label(RichText::new(h).strong());
            }
            ui.end_row();
            for (mcs, thr) in table.min_rssi_20mhz_dbm.iter().enumerate() {
                ui.label(mcs.to_string());
                ui.label(format!("{thr:.0}"));
                for s in WifiStandard::ALL {
                    let rate = table.rate_20mhz_mbps.get(s).get(mcs);
                    ui.label(rate.map_or(String::new(), |r| format!("{r:.1}")));
                }
                ui.end_row();
            }
        });
    ui.label(RichText::new(t("settings.table.note")).small().weak());
}

/// Reads a throughput table from `path`: JSON in the project-file format, then the validation
/// rules (EC-12). The error is ready for the error dialog.
pub fn read_table(path: &Path) -> Result<ThroughputTable, UserError> {
    let err = |detail: String| UserError {
        key: "settings.table.invalid",
        detail,
    };
    let text = std::fs::read_to_string(path).map_err(|e| err(e.to_string()))?;
    let dto: ThroughputV2 = serde_json::from_str(&text).map_err(|e| err(e.to_string()))?;
    let table = ThroughputTable::from(dto);
    table.validate().map_err(|e| err(e.to_string()))?;
    Ok(table)
}

/// Writes `table` to `path` as pretty JSON.
pub fn write_table(path: &Path, table: &ThroughputTable) -> Result<(), UserError> {
    let err = |detail: String| UserError {
        key: "export.failed",
        detail,
    };
    let text =
        serde_json::to_string_pretty(&ThroughputV2::from(table)).map_err(|e| err(e.to_string()))?;
    std::fs::write(path, text).map_err(|e| err(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn t33_t34_table_file_round_trip_and_rejection() {
        let dir = std::env::temp_dir().join(format!("wavemap-it10-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let path = dir.join("table.json");
        let table = ThroughputTable {
            mac_efficiency: 0.7,
            ..ThroughputTable::default()
        };
        write_table(&path, &table).expect("written");
        assert_eq!(read_table(&path).expect("read"), table);

        let bad = std::fs::read_to_string(&path)
            .expect("text")
            .replacen("-82.0", "-60.0", 1);
        std::fs::write(&path, bad).expect("write");
        let e = read_table(&path).unwrap_err();
        assert_eq!(e.key, "settings.table.invalid");
        assert!(e.detail.contains("min_rssi_20mhz_dbm"), "{}", e.detail);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
