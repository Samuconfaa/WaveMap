//! Plan panels: floors list, tool options and the properties of the selected object.
//!
//! Every change goes through `AppState::edit*`, so it is undoable; number fields use
//! `edit_coalesced` so that dragging a value is a single history step.

use eframe::egui::{self, ComboBox, DragValue, Ui};
use glam::DVec2;
use wavemap_core::geometry::point_in_polygon;
use wavemap_core::rooms;
use wavemap_core::{FloorId, Material, OpeningKind};

use crate::i18n::t;
use crate::state::{AppState, Selection};
use crate::ui::canvas::Editor;
use crate::ui::tools::Tool;

/// Distance between the elevation of a new floor and the one below, in metres.
const DEFAULT_STOREY_HEIGHT_M: f64 = 3.0;

fn material_combo(ui: &mut Ui, id: &str, current: Material) -> Option<Material> {
    let mut picked = None;
    ComboBox::from_id_salt(id)
        .selected_text(t(current.i18n_key()))
        .show_ui(ui, |ui| {
            for m in Material::ALL {
                if ui.selectable_label(current == m, t(m.i18n_key())).clicked() {
                    picked = Some(m);
                }
            }
        });
    picked.filter(|m| *m != current)
}

/// Stable history key of field `field` of object `id`.
fn key(id: u64, field: u64) -> u64 {
    id.wrapping_mul(32).wrapping_add(field)
}

/// Floors list: select, add, remove, rename, reorder, slab material.
pub fn floors_panel(ui: &mut Ui, state: &mut AppState, ed: &mut Editor) {
    ui.heading(t("panel.floors"));
    let ids: Vec<FloorId> = state.project.floors.iter().map(|f| f.id).collect();
    for id in ids.iter().copied() {
        let Some(floor) = state.project.floor(id) else {
            continue;
        };
        let selected = state.floor == Some(id);
        let name = floor.name.clone();
        if ui.selectable_label(selected, name).clicked() && !selected {
            state.floor = Some(id);
            state.selection = Selection::None;
            ed.tools.cancel();
            ed.view.needs_fit = true;
        }
    }
    ui.horizontal(|ui| {
        if ui.button(t("floors.add")).clicked() {
            let n = state.project.floors.len() + 1;
            let elevation = state
                .project
                .floors
                .last()
                .map_or(0.0, |f| f.elevation_m + DEFAULT_STOREY_HEIGHT_M);
            let name = format!("{} {n}", t("floors.default_name"));
            let r = state.edit(|p| p.add_floor(name, elevation, Material::ReinforcedConcrete));
            if let Ok(id) = r {
                state.floor = Some(id);
                state.selection = Selection::None;
                ed.view.needs_fit = true;
            }
        }
        let can_remove = state.project.floors.len() > 1 && state.floor.is_some();
        if ui
            .add_enabled(can_remove, egui::Button::new(t("floors.remove")))
            .clicked()
        {
            if let Some(id) = state.floor {
                state.edit(|p| p.remove_floor(id));
                ed.view.needs_fit = true;
            }
        }
    });
    let Some(id) = state.floor else { return };
    let Some(pos) = state.project.floors.iter().position(|f| f.id == id) else {
        return;
    };
    ui.horizontal(|ui| {
        if ui
            .add_enabled(pos > 0, egui::Button::new(t("floors.up")))
            .clicked()
        {
            state.edit(|p| p.floors.swap(pos, pos - 1));
        }
        if ui
            .add_enabled(
                pos + 1 < state.project.floors.len(),
                egui::Button::new(t("floors.down")),
            )
            .clicked()
        {
            state.edit(|p| p.floors.swap(pos, pos + 1));
        }
    });

    // Properties of the current floor.
    let Some(floor) = state.project.floor(id) else {
        return;
    };
    let (mut name, mut elevation, slab) =
        (floor.name.clone(), floor.elevation_m, floor.slab_material);
    ui.horizontal(|ui| {
        ui.label(t("prop.name"));
        if ui.text_edit_singleline(&mut name).changed() {
            state.edit_coalesced(key(id.0, 0), |p| {
                if let Some(f) = p.floor_mut_by_id(id) {
                    f.name = name.clone();
                }
            });
        }
    });
    ui.horizontal(|ui| {
        ui.label(t("prop.elevation"));
        if ui
            .add(
                DragValue::new(&mut elevation)
                    .speed(0.05)
                    .range(-100.0..=1000.0)
                    .suffix(" m"),
            )
            .changed()
        {
            state.edit_coalesced(key(id.0, 1), |p| {
                if let Some(f) = p.floor_mut_by_id(id) {
                    f.elevation_m = elevation;
                }
            });
        }
    });
    ui.horizontal(|ui| {
        ui.label(t("prop.slab"));
        if let Some(m) = material_combo(ui, "slab_material", slab) {
            state.edit(|p| {
                if let Some(f) = p.floor_mut_by_id(id) {
                    f.slab_material = m;
                }
            });
        }
    });
}

/// Options of the active tool (material and thickness of new walls).
pub fn tool_options(ui: &mut Ui, ed: &mut Editor) {
    ui.heading(t("panel.tool_options"));
    ui.label(t(ed.tools.tool.hint_key()));
    if ed.tools.tool == Tool::Wall {
        ui.horizontal(|ui| {
            ui.label(t("prop.material"));
            if let Some(m) = material_combo(ui, "new_wall_material", ed.wall_material) {
                ed.wall_material = m;
                ed.wall_thickness_cm = m.default_thickness_cm();
            }
        });
        ui.horizontal(|ui| {
            ui.label(t("prop.thickness"));
            ui.add(
                DragValue::new(&mut ed.wall_thickness_cm)
                    .speed(0.1)
                    .range(0.1..=200.0)
                    .suffix(" cm"),
            );
        });
    }
}

pub(super) fn xy_row(ui: &mut Ui, label: &str, v: &mut DVec2) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label(label);
        changed |= ui
            .add(
                DragValue::new(&mut v.x)
                    .speed(0.01)
                    .suffix(" m")
                    .prefix("x "),
            )
            .changed();
        changed |= ui
            .add(
                DragValue::new(&mut v.y)
                    .speed(0.01)
                    .suffix(" m")
                    .prefix("y "),
            )
            .changed();
    });
    changed
}

/// Properties of the selected object.
pub fn properties_panel(ui: &mut Ui, state: &mut AppState) {
    ui.heading(t("panel.properties"));
    let Some(fid) = state.floor else { return };
    match state.selection {
        Selection::None => {
            ui.label(t("prop.nothing_selected"));
        }
        Selection::Wall(id) => wall_properties(ui, state, fid, id),
        Selection::Opening(id) => opening_properties(ui, state, fid, id),
        Selection::Room(id) => room_properties(ui, state, fid, id),
        Selection::UnnamedRoom(p) => unnamed_room_properties(ui, state, fid, p),
        Selection::Router(id) => super::routers::router_properties(ui, state, id),
    }
}

fn wall_properties(ui: &mut Ui, state: &mut AppState, fid: FloorId, id: wavemap_core::WallId) {
    let Some(w) = state
        .project
        .floor(fid)
        .and_then(|f| f.walls.iter().find(|w| w.id == id))
        .cloned()
    else {
        return;
    };
    ui.label(format!("{}: {:.2} m", t("prop.length"), w.length_m()));
    ui.horizontal(|ui| {
        ui.label(t("prop.material"));
        if let Some(m) = material_combo(ui, "wall_material", w.material) {
            state.edit(|p| {
                if let Some(x) = wall_mut(p, fid, id) {
                    x.material = m;
                }
            });
        }
    });
    let mut th = w.thickness_cm;
    ui.horizontal(|ui| {
        ui.label(t("prop.thickness"));
        if ui
            .add(
                DragValue::new(&mut th)
                    .speed(0.1)
                    .range(0.1..=200.0)
                    .suffix(" cm"),
            )
            .changed()
        {
            state.edit_coalesced(key(id.0, 2), |p| {
                if let Some(x) = wall_mut(p, fid, id) {
                    x.thickness_cm = th;
                }
            });
        }
    });
    let (mut a, mut b) = (w.a, w.b);
    if xy_row(ui, &t("prop.start"), &mut a) {
        state.edit_coalesced(key(id.0, 3), |p| {
            if let Some(x) = wall_mut(p, fid, id) {
                x.a = a;
            }
        });
    }
    if xy_row(ui, &t("prop.end"), &mut b) {
        state.edit_coalesced(key(id.0, 4), |p| {
            if let Some(x) = wall_mut(p, fid, id) {
                x.b = b;
            }
        });
    }
    if ui.button(t("action.delete")).clicked() {
        state.edit(|p| p.remove_wall(fid, id));
    }
}

fn wall_mut(
    p: &mut wavemap_core::Project,
    fid: FloorId,
    id: wavemap_core::WallId,
) -> Option<&mut wavemap_core::Wall> {
    p.floor_mut_by_id(fid)?
        .walls
        .iter_mut()
        .find(|w| w.id == id)
}

fn opening_properties(
    ui: &mut Ui,
    state: &mut AppState,
    fid: FloorId,
    id: wavemap_core::OpeningId,
) {
    let Some(o) = state
        .project
        .floor(fid)
        .and_then(|f| f.openings.iter().find(|o| o.id == id))
        .cloned()
    else {
        return;
    };
    let wall_len = state
        .project
        .floor(fid)
        .and_then(|f| f.walls.iter().find(|w| w.id == o.wall))
        .map_or(0.0, wavemap_core::Wall::length_m);
    let kind_key = match o.kind {
        OpeningKind::Door => "prop.door",
        OpeningKind::Window => "prop.window",
    };
    ui.label(t(kind_key));
    let edit_opening =
        |state: &mut AppState, k: Option<u64>, f: &dyn Fn(&mut wavemap_core::Opening)| {
            let apply = |p: &mut wavemap_core::Project| {
                if let Some(x) = p
                    .floor_mut_by_id(fid)
                    .and_then(|fl| fl.openings.iter_mut().find(|x| x.id == id))
                {
                    f(x);
                }
            };
            match k {
                Some(k) => state.edit_coalesced(k, apply),
                None => state.edit(apply),
            }
        };
    ui.horizontal(|ui| {
        ui.label(t("prop.material"));
        if let Some(m) = material_combo(ui, "opening_material", o.material) {
            edit_opening(state, None, &|x| x.material = m);
        }
    });
    let mut th = o.thickness_cm;
    ui.horizontal(|ui| {
        ui.label(t("prop.thickness"));
        if ui
            .add(
                DragValue::new(&mut th)
                    .speed(0.1)
                    .range(0.1..=200.0)
                    .suffix(" cm"),
            )
            .changed()
        {
            edit_opening(state, Some(key(id.0, 2)), &|x| x.thickness_cm = th);
        }
    });
    let mut width = o.width_m;
    ui.horizontal(|ui| {
        ui.label(t("prop.width"));
        if ui
            .add(
                DragValue::new(&mut width)
                    .speed(0.01)
                    .range(0.1..=wall_len.max(0.1))
                    .suffix(" m"),
            )
            .changed()
        {
            edit_opening(state, Some(key(id.0, 5)), &|x| x.width_m = width);
        }
    });
    let mut offset = o.offset_m;
    ui.horizontal(|ui| {
        ui.label(t("prop.offset"));
        if ui
            .add(
                DragValue::new(&mut offset)
                    .speed(0.01)
                    .range(0.0..=(wall_len - o.width_m).max(0.0))
                    .suffix(" m"),
            )
            .changed()
        {
            edit_opening(state, Some(key(id.0, 6)), &|x| x.offset_m = offset);
        }
    });
    if o.kind == OpeningKind::Door {
        let mut open = o.open;
        if ui.checkbox(&mut open, t("prop.door_open")).changed() {
            edit_opening(state, None, &|x| x.open = open);
        }
    }
    if ui.button(t("action.delete")).clicked() {
        state.edit(|p| p.remove_opening(fid, id));
    }
}

fn room_properties(ui: &mut Ui, state: &mut AppState, fid: FloorId, id: wavemap_core::RoomId) {
    let Some(r) = state
        .project
        .floor(fid)
        .and_then(|f| f.rooms.iter().find(|r| r.id == id))
        .cloned()
    else {
        return;
    };
    let mut name = r.name.clone();
    ui.horizontal(|ui| {
        ui.label(t("prop.name"));
        if ui.text_edit_singleline(&mut name).changed() {
            state.edit_coalesced(key(id.0, 0), |p| {
                if let Some(x) = p
                    .floor_mut_by_id(fid)
                    .and_then(|f| f.rooms.iter_mut().find(|x| x.id == id))
                {
                    x.name = name.clone();
                }
            });
        }
    });
    if ui.button(t("room.remove_name")).clicked() {
        state.edit(|p| p.remove_room(fid, id));
    }
}

fn unnamed_room_properties(ui: &mut Ui, state: &mut AppState, fid: FloorId, point: DVec2) {
    ui.label(t("room.detected_unnamed"));
    let n = state.project.floor(fid).map_or(0, |f| f.rooms.len()) + 1;
    if ui.button(t("room.assign_name")).clicked() {
        // The room must be inside a detected closed loop for the name to attach to it.
        let inside = state
            .detected_rooms(fid)
            .iter()
            .any(|r| point_in_polygon(point, &r.polygon));
        if inside && rooms::room_at(state.detected_rooms(fid), point).is_some() {
            let name = format!("{} {n}", t("room.default_name"));
            let r = state.edit(|p| p.add_room(fid, name, point));
            if let Ok(id) = r {
                state.selection = Selection::Room(id);
            }
        }
    }
}
