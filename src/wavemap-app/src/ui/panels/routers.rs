//! Router panels: the catalogue (built-in + user), the form for custom entries, the list of
//! routers in the project and the properties of the selected router.
//!
//! RF parameters (dBm, dBi, channel width, beamwidth) are shown only in advanced mode; the
//! default view describes a router in plain words.

use eframe::egui::{self, ComboBox, DragValue, TextEdit, Ui};
use wavemap_core::{
    AntennaPattern, Band, PerBand, RouterEntry, RouterId, RouterInstance, RouterSpec, WifiStandard,
};

use crate::i18n::t;
use crate::state::{AppState, Selection, UserError};
use crate::ui::canvas::Editor;
use crate::ui::panels::plan::xy_row;
use crate::ui::tools::Tool;

/// Beamwidth given to a router switched to a sector antenna.
const DEFAULT_BEAMWIDTH_DEG: f64 = 120.0;
/// Front-to-back ratio given to a router switched to a sector antenna.
const DEFAULT_FRONT_TO_BACK_DB: f64 = 15.0;
/// Channel widths offered by the form.
const WIDTHS: [u16; 5] = [20, 40, 80, 160, 320];

const STANDARDS: [WifiStandard; 4] = [
    WifiStandard::N,
    WifiStandard::Ac,
    WifiStandard::Ax,
    WifiStandard::Be,
];

/// i18n key of a Wi-Fi standard.
pub const fn standard_key(s: WifiStandard) -> &'static str {
    match s {
        WifiStandard::N => "router.std.n",
        WifiStandard::Ac => "router.std.ac",
        WifiStandard::Ax => "router.std.ax",
        WifiStandard::Be => "router.std.be",
    }
}

/// Plain-language power class from the 2.4 GHz transmit power.
fn power_key(tx_dbm: f64) -> &'static str {
    if tx_dbm < 15.0 {
        "router.power.low"
    } else if tx_dbm <= 20.0 {
        "router.power.medium"
    } else {
        "router.power.high"
    }
}

/// Values of the "new custom router" form.
#[derive(Debug, Clone, PartialEq)]
pub struct CustomForm {
    vendor: String,
    model: String,
    standard: WifiStandard,
    antennas: u8,
    tx_dbm: PerBand<f64>,
    gain_dbi: f64,
    width_mhz: PerBand<u16>,
}

impl Default for CustomForm {
    fn default() -> Self {
        Self {
            vendor: String::new(),
            model: String::new(),
            standard: WifiStandard::Ax,
            antennas: 4,
            tx_dbm: PerBand::splat(20.0),
            gain_dbi: 3.0,
            width_mhz: PerBand {
                ghz2_4: 40,
                ghz5: 160,
            },
        }
    }
}

/// `UserError` for a form problem, found before the entry reaches the database.
fn form_error(key: &'static str) -> UserError {
    UserError {
        key,
        detail: String::new(),
    }
}

fn slug(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    out.trim_end_matches('-').to_owned()
}

impl CustomForm {
    /// Builds the catalogue entry, or says what is wrong (E09: zero TX power, missing model).
    fn to_entry(&self, taken: impl Fn(&str) -> bool) -> Result<RouterEntry, UserError> {
        if self.model.trim().is_empty() {
            return Err(form_error("router.err.model_empty"));
        }
        if self.tx_dbm.ghz2_4 <= 0.0 || self.tx_dbm.ghz5 <= 0.0 {
            return Err(form_error("router.err.tx_zero"));
        }
        let vendor = if self.vendor.trim().is_empty() {
            "Custom".to_owned()
        } else {
            self.vendor.trim().to_owned()
        };
        let base = format!("user-{}", slug(&format!("{vendor} {}", self.model)));
        let mut id = base.clone();
        let mut n = 2;
        while taken(&id) {
            id = format!("{base}-{n}");
            n += 1;
        }
        Ok(RouterEntry {
            id,
            vendor,
            model: self.model.trim().to_owned(),
            standard: self.standard,
            antennas: self.antennas,
            tx_power_dbm: self.tx_dbm,
            antenna_gain_dbi: self.gain_dbi,
            channel_width_mhz: self.width_mhz,
        })
    }
}

/// UI-only state of the router panel.
#[derive(Debug, Default)]
pub struct RoutersUi {
    search: String,
    form: CustomForm,
}

fn width_combo(ui: &mut Ui, id: &str, v: &mut u16) {
    ComboBox::from_id_salt(id)
        .selected_text(format!("{v} MHz"))
        .show_ui(ui, |ui| {
            for w in WIDTHS {
                ui.selectable_value(v, w, format!("{w} MHz"));
            }
        });
}

fn standard_combo(ui: &mut Ui, id: &str, v: &mut WifiStandard) {
    ComboBox::from_id_salt(id)
        .selected_text(t(standard_key(*v)))
        .show_ui(ui, |ui| {
            for s in STANDARDS {
                ui.selectable_value(v, s, t(standard_key(s)));
            }
        });
}

/// Description of a catalogue entry: plain words, plus the RF values in advanced mode.
fn entry_details(ui: &mut Ui, e: &RouterEntry, advanced: bool) {
    ui.label(format!(
        "{}: {}",
        t("router.standard"),
        t(standard_key(e.standard))
    ));
    ui.label(format!("{}: {}", t("router.antennas"), e.antennas));
    ui.label(format!(
        "{}: {}",
        t("router.power"),
        t(power_key(e.tx_power_dbm.ghz2_4))
    ));
    if advanced {
        ui.label(format!(
            "TX: {:.1} dBm (2.4 GHz) · {:.1} dBm (5 GHz)",
            e.tx_power_dbm.ghz2_4, e.tx_power_dbm.ghz5
        ));
        ui.label(format!(
            "{}: {:.1} dBi",
            t("router.gain"),
            e.antenna_gain_dbi
        ));
        ui.label(format!(
            "{}: {} / {} MHz",
            t("router.width"),
            e.channel_width_mhz.ghz2_4,
            e.channel_width_mhz.ghz5
        ));
    }
}

/// Name shown for a catalogue entry: `vendor model`, or the model alone when it already starts
/// with the vendor name (the built-in entries are named "Generic Wi-Fi 6 …" by vendor "Generic").
pub fn entry_label(vendor: &str, model: &str) -> String {
    let (v, m) = (vendor.trim(), model.trim());
    let starts = m
        .get(..v.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(v))
        && m[v.len()..].chars().next().is_none_or(char::is_whitespace);
    if v.is_empty() || starts {
        m.to_string()
    } else {
        format!("{v} {m}")
    }
}

/// The catalogue: search, pick, details, custom entries. Picking arms the placement tool.
pub fn catalog_panel(ui: &mut Ui, rui: &mut RoutersUi, state: &mut AppState, ed: &mut Editor) {
    ui.heading(t("panel.router_catalog"));
    ui.add(
        TextEdit::singleline(&mut rui.search)
            .hint_text(t("router.search"))
            .desired_width(f32::INFINITY),
    );
    let needle = rui.search.trim().to_lowercase();
    let rows: Vec<(String, String, bool)> = state
        .catalog
        .builtin()
        .iter()
        .map(|e| (e, false))
        .chain(state.catalog.user().iter().map(|e| (e, true)))
        .filter(|(e, _)| {
            needle.is_empty()
                || entry_label(&e.vendor, &e.model)
                    .to_lowercase()
                    .contains(&needle)
        })
        .map(|(e, user)| (e.id.clone(), entry_label(&e.vendor, &e.model), user))
        .collect();
    egui::ScrollArea::vertical()
        .id_salt("catalog_list")
        .max_height(160.0)
        .show(ui, |ui| {
            for (id, label, user) in &rows {
                let picked = state.picked_entry.as_deref() == Some(id.as_str());
                let text = if *user {
                    format!("{label} ({})", t("router.user_tag"))
                } else {
                    label.clone()
                };
                if ui.selectable_label(picked, text).clicked() {
                    state.picked_entry = Some(id.clone());
                    ed.tools.set_tool(Tool::Router);
                }
            }
        });
    if rows.is_empty() {
        ui.label(t("router.none_found"));
    }
    let advanced = state.advanced;
    let picked = state
        .picked_entry
        .clone()
        .and_then(|id| state.catalog.find(&id).cloned());
    if let Some(e) = picked {
        ui.separator();
        ui.strong(entry_label(&e.vendor, &e.model));
        entry_details(ui, &e, advanced);
        ui.label(t("router.click_to_place"));
        if state.catalog.user().iter().any(|u| u.id == e.id)
            && ui.button(t("router.delete_entry")).clicked()
        {
            match state.catalog.remove_user(&e.id) {
                Ok(()) => state.picked_entry = None,
                Err(err) => {
                    state.error = Some(UserError {
                        key: "error.router_db",
                        detail: err.to_string(),
                    });
                }
            }
        }
    }
    custom_form(ui, rui, state);
}

fn custom_form(ui: &mut Ui, rui: &mut RoutersUi, state: &mut AppState) {
    let advanced = state.advanced;
    egui::CollapsingHeader::new(t("router.custom"))
        .id_salt("custom_router")
        .show(ui, |ui| {
            let f = &mut rui.form;
            ui.horizontal(|ui| {
                ui.label(t("router.vendor"));
                ui.text_edit_singleline(&mut f.vendor);
            });
            ui.horizontal(|ui| {
                ui.label(t("router.model"));
                ui.text_edit_singleline(&mut f.model);
            });
            ui.horizontal(|ui| {
                ui.label(t("router.standard"));
                standard_combo(ui, "form_standard", &mut f.standard);
            });
            ui.horizontal(|ui| {
                ui.label(t("router.antennas"));
                ui.add(DragValue::new(&mut f.antennas).range(1..=16));
            });
            ui.horizontal(|ui| {
                ui.label(t("router.tx_24"));
                ui.add(
                    DragValue::new(&mut f.tx_dbm.ghz2_4)
                        .range(0.0..=36.0)
                        .suffix(" dBm"),
                );
            });
            ui.horizontal(|ui| {
                ui.label(t("router.tx_5"));
                ui.add(
                    DragValue::new(&mut f.tx_dbm.ghz5)
                        .range(0.0..=36.0)
                        .suffix(" dBm"),
                );
            });
            if advanced {
                ui.horizontal(|ui| {
                    ui.label(t("router.gain"));
                    ui.add(
                        DragValue::new(&mut f.gain_dbi)
                            .range(0.0..=15.0)
                            .suffix(" dBi"),
                    );
                });
                ui.horizontal(|ui| {
                    ui.label(t("router.width"));
                    width_combo(ui, "form_w24", &mut f.width_mhz.ghz2_4);
                    width_combo(ui, "form_w5", &mut f.width_mhz.ghz5);
                });
            }
            if ui.button(t("router.add_entry")).clicked() {
                let entry = f.to_entry(|id| state.catalog.find(id).is_some());
                let result = entry.and_then(|e| {
                    let id = e.id.clone();
                    state
                        .catalog
                        .add_user(e)
                        .map(|()| id)
                        .map_err(|err| UserError {
                            key: "error.router_db",
                            detail: err.to_string(),
                        })
                });
                match result {
                    Ok(id) => {
                        state.picked_entry = Some(id);
                        rui.form = CustomForm::default();
                    }
                    Err(e) => state.error = Some(e),
                }
            }
        });
}

/// Routers of the project: name and floor; a click selects the router.
pub fn project_routers_panel(ui: &mut Ui, state: &mut AppState) {
    ui.heading(t("panel.project_routers"));
    if state.project.routers.is_empty() {
        ui.label(t("router.none_in_project"));
        return;
    }
    let rows: Vec<(RouterId, String, Option<String>, wavemap_core::FloorId)> = state
        .project
        .routers
        .iter()
        .map(|r| {
            (
                r.id,
                r.name.clone(),
                state.project.floor(r.floor).map(|f| f.name.clone()),
                r.floor,
            )
        })
        .collect();
    for (id, name, floor_name, floor) in rows {
        let label = format!("{name} [{}]", floor_name.unwrap_or_default());
        if ui
            .selectable_label(state.selection == Selection::Router(id), label)
            .clicked()
        {
            state.floor = Some(floor);
            state.selection = Selection::Router(id);
        }
    }
}

fn router_mut(p: &mut wavemap_core::Project, id: RouterId) -> Option<&mut RouterInstance> {
    p.routers.iter_mut().find(|r| r.id == id)
}

fn key(id: RouterId, field: u64) -> u64 {
    id.0.wrapping_mul(32).wrapping_add(10 + field)
}

/// Properties of the selected router.
pub fn router_properties(ui: &mut Ui, state: &mut AppState, id: RouterId) {
    let Some(r) = state.project.router(id).cloned() else {
        return;
    };
    let mut name = r.name.clone();
    ui.horizontal(|ui| {
        ui.label(t("prop.name"));
        if ui.text_edit_singleline(&mut name).changed() {
            state.edit_coalesced(key(id, 0), |p| {
                if let Some(x) = router_mut(p, id) {
                    x.name = name;
                }
            });
        }
    });
    ui.label(entry_label(&r.spec.vendor, &r.spec.model));
    // Floor.
    let floors: Vec<_> = state
        .project
        .floors
        .iter()
        .map(|f| (f.id, f.name.clone()))
        .collect();
    ui.horizontal(|ui| {
        ui.label(t("router.floor"));
        let current = floors
            .iter()
            .find(|(f, _)| *f == r.floor)
            .map_or_else(String::new, |(_, n)| n.clone());
        ComboBox::from_id_salt("router_floor")
            .selected_text(current)
            .show_ui(ui, |ui| {
                for (fid, fname) in &floors {
                    if ui.selectable_label(*fid == r.floor, fname).clicked() && *fid != r.floor {
                        let target = *fid;
                        let moved = state.edit(|p| p.move_router_to_floor(id, target));
                        if let Err(e) = moved {
                            state.error = Some(UserError {
                                key: "error.invalid_value",
                                detail: e.to_string(),
                            });
                        }
                        state.floor = Some(target);
                    }
                }
            });
    });
    let mut pos = r.position;
    if xy_row(ui, &t("prop.position"), &mut pos) {
        state.edit_coalesced(key(id, 1), |p| {
            if let Some(x) = router_mut(p, id) {
                x.position = pos;
            }
        });
    }
    let mut height = r.height_m;
    ui.horizontal(|ui| {
        ui.label(t("router.height"));
        if ui
            .add(
                DragValue::new(&mut height)
                    .speed(0.01)
                    .range(0.0..=5.0)
                    .suffix(" m"),
            )
            .changed()
        {
            state.edit_coalesced(key(id, 2), |p| {
                if let Some(x) = router_mut(p, id) {
                    x.height_m = height;
                }
            });
        }
    });
    let mut rot = r.rotation_deg;
    ui.horizontal(|ui| {
        ui.label(t("router.rotation"));
        if ui
            .add(
                DragValue::new(&mut rot)
                    .speed(1.0)
                    .range(-360.0..=360.0)
                    .suffix("°"),
            )
            .changed()
        {
            state.edit_coalesced(key(id, 3), |p| {
                if let Some(x) = router_mut(p, id) {
                    x.rotation_deg = rot;
                }
            });
        }
    });
    entry_like_details(ui, &r.spec, state.advanced);
    if state.advanced {
        pattern_editor(ui, state, id, r.spec.pattern);
    }
    if ui.button(t("action.delete")).clicked() {
        state.edit(|p| p.remove_router(id));
    }
}

fn entry_like_details(ui: &mut Ui, spec: &RouterSpec, advanced: bool) {
    ui.label(format!(
        "{}: {} · {}: {}",
        t("router.standard"),
        t(standard_key(spec.standard)),
        t("router.antennas"),
        spec.antennas
    ));
    ui.label(format!(
        "{}: {}",
        t("router.power"),
        t(power_key(spec.tx_power_dbm.get(Band::Ghz2_4)))
    ));
    if advanced {
        ui.label(format!(
            "TX: {:.1} dBm (2.4 GHz) · {:.1} dBm (5 GHz)",
            spec.tx_power_dbm.get(Band::Ghz2_4),
            spec.tx_power_dbm.get(Band::Ghz5)
        ));
    }
}

fn pattern_editor(ui: &mut Ui, state: &mut AppState, id: RouterId, pattern: AntennaPattern) {
    let directional = matches!(pattern, AntennaPattern::Directional { .. });
    ui.horizontal(|ui| {
        ui.label(t("router.pattern"));
        if ui
            .selectable_label(!directional, t("router.pattern.omni"))
            .clicked()
            && directional
        {
            state.edit(|p| {
                if let Some(x) = router_mut(p, id) {
                    x.spec.pattern = AntennaPattern::Omni;
                }
            });
        }
        if ui
            .selectable_label(directional, t("router.pattern.sector"))
            .clicked()
            && !directional
        {
            state.edit(|p| {
                if let Some(x) = router_mut(p, id) {
                    x.spec.pattern = AntennaPattern::Directional {
                        beamwidth_deg: DEFAULT_BEAMWIDTH_DEG,
                        front_to_back_db: DEFAULT_FRONT_TO_BACK_DB,
                    };
                }
            });
        }
    });
    if let AntennaPattern::Directional {
        mut beamwidth_deg,
        mut front_to_back_db,
    } = pattern
    {
        let mut changed = false;
        ui.horizontal(|ui| {
            ui.label(t("router.beamwidth"));
            changed |= ui
                .add(
                    DragValue::new(&mut beamwidth_deg)
                        .range(10.0..=360.0)
                        .suffix("°"),
                )
                .changed();
        });
        ui.horizontal(|ui| {
            ui.label(t("router.front_to_back"));
            changed |= ui
                .add(
                    DragValue::new(&mut front_to_back_db)
                        .range(0.0..=40.0)
                        .suffix(" dB"),
                )
                .changed();
        });
        if changed {
            state.edit_coalesced(key(id, 4), |p| {
                if let Some(x) = router_mut(p, id) {
                    x.spec.pattern = AntennaPattern::Directional {
                        beamwidth_deg,
                        front_to_back_db,
                    };
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn t74_vendor_is_not_repeated_in_the_label() {
        assert_eq!(
            entry_label("Generic", "Generic Wi-Fi 6 (802.11ax) 2x2"),
            "Generic Wi-Fi 6 (802.11ax) 2x2"
        );
        assert_eq!(entry_label("generic", "GENERIC X"), "GENERIC X");
        assert_eq!(entry_label("Acme", "AX3000"), "Acme AX3000");
        // A model that only starts with the same letters keeps the vendor.
        assert_eq!(entry_label("Asus", "AsusWrt RT-1"), "Asus AsusWrt RT-1");
        assert_eq!(entry_label("", "Solo"), "Solo");
    }

    use super::*;

    fn form() -> CustomForm {
        CustomForm {
            model: "X1".into(),
            ..CustomForm::default()
        }
    }

    /// E09: zero transmit power is refused with a specific message.
    #[test]
    fn e09_zero_tx_is_refused() {
        let mut f = form();
        f.tx_dbm.ghz5 = 0.0;
        assert_eq!(f.to_entry(|_| false).unwrap_err().key, "router.err.tx_zero");
    }

    #[test]
    fn missing_model_is_refused() {
        let f = CustomForm::default();
        assert_eq!(
            f.to_entry(|_| false).unwrap_err().key,
            "router.err.model_empty"
        );
    }

    #[test]
    fn ids_are_unique_and_slugged() {
        let e = form().to_entry(|id| id == "user-custom-x1").unwrap();
        assert_eq!(e.id, "user-custom-x1-2");
        assert_eq!(e.vendor, "Custom");
        assert!(e.check().is_ok());
    }
}
