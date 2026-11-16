//! The 2D plan canvas: world <-> screen transform, grid, drawing of the plan and the tool
//! interaction (pan, zoom, draw, select, drag, delete).
//!
//! The model uses metres with Y pointing **up**; the screen has Y pointing down, so the transform
//! flips Y. Drawing is split in layers: [`draw_plan`] (grid, rooms, walls, openings, selection)
//! and [`draw_overlay`] (routers now, results/heatmap in later iterations), so later layers do
//! not touch the drawing tools.

use eframe::egui::{
    self, Align2, Color32, CursorIcon, FontId, Key, PointerButton, Pos2, Rect, Sense, Shape,
    Stroke, Ui, Vec2,
};
use glam::DVec2;
use wavemap_core::geometry::{point_in_polygon, polygon_signed_area};
use wavemap_core::rooms::{self, DetectedRoom};
use wavemap_core::validation::Subject;
use wavemap_core::{
    AntennaPattern, Floor, FloorId, Material, OpeningKind, RouterId, Severity, WallId,
};

use crate::i18n::t;
use crate::state::{AppState, DEFAULT_ROUTER_HEIGHT_M, Selection, UserError};
use crate::ui::tools::{
    DOOR_WIDTH_M, Drag, End, Hit, ROTATE_HANDLE_PX, SnapConfig, Tool, ToolState, WINDOW_WIDTH_M,
    direction, hit_test, opening_placement, rotation_towards, router_at, snap,
};

/// Pointer tolerance for hit-testing and snapping, in screen pixels.
const HIT_TOL_PX: f64 = 8.0;
/// Zoom limits in pixels per metre.
const MIN_SCALE: f64 = 2.0;
const MAX_SCALE: f64 = 2000.0;
/// Pixels per metre of a fresh view.
const DEFAULT_SCALE: f64 = 60.0;

/// Pan/zoom state of the canvas.
#[derive(Debug, Clone, Copy)]
pub struct View {
    /// World point shown at the centre of the canvas (metres).
    pub center: DVec2,
    /// Zoom, in pixels per metre.
    pub px_per_m: f64,
    /// Fit the plan into the canvas on the next frame.
    pub needs_fit: bool,
}

impl Default for View {
    fn default() -> Self {
        Self {
            center: DVec2::new(5.0, 4.0),
            px_per_m: DEFAULT_SCALE,
            needs_fit: true,
        }
    }
}

impl View {
    /// World point -> screen position inside `rect`.
    pub fn to_screen(self, rect: Rect, p: DVec2) -> Pos2 {
        let c = rect.center();
        Pos2::new(
            c.x + ((p.x - self.center.x) * self.px_per_m) as f32,
            c.y - ((p.y - self.center.y) * self.px_per_m) as f32,
        )
    }

    /// Screen position -> world point.
    pub fn to_world(self, rect: Rect, s: Pos2) -> DVec2 {
        let c = rect.center();
        DVec2::new(
            self.center.x + f64::from(s.x - c.x) / self.px_per_m,
            self.center.y - f64::from(s.y - c.y) / self.px_per_m,
        )
    }

    /// Zooms by `factor` keeping the world point under `anchor` fixed.
    pub fn zoom_at(&mut self, rect: Rect, anchor: Pos2, factor: f64) {
        let before = self.to_world(rect, anchor);
        self.px_per_m = (self.px_per_m * factor).clamp(MIN_SCALE, MAX_SCALE);
        let after = self.to_world(rect, anchor);
        self.center += before - after;
    }

    /// Fits the box `min..max` (metres) into `rect` with a margin.
    pub fn fit(&mut self, rect: Rect, min: DVec2, max: DVec2) {
        let size = (max - min).max(DVec2::splat(1.0));
        let sx = f64::from(rect.width()) / size.x;
        let sy = f64::from(rect.height()) / size.y;
        self.px_per_m = (sx.min(sy) * 0.85).clamp(MIN_SCALE, MAX_SCALE);
        self.center = (min + max) / 2.0;
        self.needs_fit = false;
    }
}

/// Everything the canvas and the toolbar share between frames.
pub struct Editor {
    /// Pan / zoom.
    pub view: View,
    /// Active tool and its transient state.
    pub tools: ToolState,
    /// Snapping options.
    pub snap: SnapConfig,
    /// Show the grid.
    pub show_grid: bool,
    /// Material of new walls.
    pub wall_material: Material,
    /// Thickness of new walls in centimetres.
    pub wall_thickness_cm: f64,
    /// Last pointer position in world metres (for the status bar).
    pub pointer_m: Option<DVec2>,
    /// Simulation result to draw under the walls (set by the app each frame).
    pub result_layer: Option<crate::jobs::ResultLayer>,
    /// Legend of the result (set by the app each frame).
    pub legend: Option<crate::ui::legend::Legend>,
    /// Screen rectangle of the canvas in the last frame (for the PNG export crop).
    pub canvas_rect: Option<Rect>,
    /// Calibration measurements of the shown floor (set by the app each frame).
    pub markers: Vec<crate::calib::MeasurementMarker>,
}

impl Default for Editor {
    fn default() -> Self {
        Self {
            view: View::default(),
            tools: ToolState::default(),
            snap: SnapConfig::default(),
            show_grid: true,
            wall_material: Material::Brick,
            wall_thickness_cm: Material::Brick.default_thickness_cm(),
            pointer_m: None,
            result_layer: None,
            legend: None,
            canvas_rect: None,
            markers: Vec::new(),
        }
    }
}

impl Editor {
    /// Centres the view on `p` (validation list navigation).
    pub fn focus(&mut self, p: DVec2) {
        self.view.center = p;
        self.view.needs_fit = false;
    }
}

fn material_color(m: Material) -> Color32 {
    match m {
        Material::Drywall => Color32::from_rgb(170, 170, 175),
        Material::Brick => Color32::from_rgb(178, 84, 60),
        Material::ReinforcedConcrete => Color32::from_rgb(90, 92, 98),
        Material::Glass => Color32::from_rgb(90, 190, 220),
        Material::Wood => Color32::from_rgb(160, 110, 60),
    }
}

/// Bounding box of everything on `floor`, or a default 12 x 8 m box.
fn floor_bounds(floor: &Floor) -> (DVec2, DVec2) {
    let mut pts = floor.walls.iter().flat_map(|w| [w.a, w.b]);
    match pts.next() {
        None => (DVec2::new(-1.0, -1.0), DVec2::new(11.0, 7.0)),
        Some(first) => pts.fold((first, first), |(lo, hi), p| (lo.min(p), hi.max(p))),
    }
}

/// Nice grid step (metres) so that grid lines are at least ~14 px apart.
fn grid_step_m(px_per_m: f64) -> f64 {
    const STEPS: [f64; 10] = [0.05, 0.1, 0.25, 0.5, 1.0, 2.0, 5.0, 10.0, 25.0, 50.0];
    STEPS
        .iter()
        .copied()
        .find(|s| s * px_per_m >= 14.0)
        .unwrap_or(100.0)
}

fn report<T, E: std::fmt::Display>(state: &mut AppState, r: Result<T, E>) -> Option<T> {
    match r {
        Ok(v) => Some(v),
        Err(e) => {
            state.error = Some(UserError {
                key: "error.invalid_value",
                detail: e.to_string(),
            });
            None
        }
    }
}

/// Shows the canvas and handles its interaction. `floor_id` is the floor being edited.
pub fn show(ui: &mut Ui, ed: &mut Editor, state: &mut AppState) {
    let size = ui.available_size();
    let (response, painter) = ui.allocate_painter(size, Sense::click_and_drag());
    let rect = response.rect;
    ed.canvas_rect = Some(rect);
    let Some(floor_id) = state.floor else {
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            t("canvas.no_floor"),
            FontId::proportional(16.0),
            ui.visuals().weak_text_color(),
        );
        return;
    };

    // --- view: fit, pan, zoom -------------------------------------------------------------
    if ed.view.needs_fit {
        if let Some(f) = state.project.floor(floor_id) {
            let (lo, hi) = floor_bounds(f);
            ed.view.fit(rect, lo, hi);
        }
    }
    let space = ui.input(|i| i.key_down(Key::Space));
    let panning = response.dragged_by(PointerButton::Middle)
        || response.dragged_by(PointerButton::Secondary)
        || (space && response.dragged_by(PointerButton::Primary));
    if panning {
        let d = response.drag_delta();
        ed.view.center.x -= f64::from(d.x) / ed.view.px_per_m;
        ed.view.center.y += f64::from(d.y) / ed.view.px_per_m;
    }
    if response.hovered() {
        let (scroll, zoom, pos) = ui.input(|i| {
            (
                i.smooth_scroll_delta,
                i.zoom_delta(),
                i.pointer.hover_pos().unwrap_or(rect.center()),
            )
        });
        if zoom != 1.0 {
            ed.view.zoom_at(rect, pos, f64::from(zoom));
        } else if scroll != Vec2::ZERO {
            ed.view.center.x -= f64::from(scroll.x) / ed.view.px_per_m;
            ed.view.center.y += f64::from(scroll.y) / ed.view.px_per_m;
        }
    }

    // --- pointer in world space -----------------------------------------------------------
    let tol_m = HIT_TOL_PX / ed.view.px_per_m;
    let pointer = response
        .interact_pointer_pos()
        .or_else(|| response.hover_pos())
        .map(|s| ed.view.to_world(rect, s));
    ed.pointer_m = pointer;
    let rooms_on_floor: Vec<DetectedRoom> = state.detected_rooms(floor_id).to_vec();
    let router_issues: Vec<(RouterId, Severity)> = state
        .issues()
        .iter()
        .flat_map(|i| {
            i.subjects.iter().filter_map(move |s| match s {
                Subject::Router(id) => Some((*id, i.severity)),
                _ => None,
            })
        })
        .collect();

    // --- interaction ----------------------------------------------------------------------
    if !panning && !space {
        interact(
            &response,
            ed,
            state,
            floor_id,
            pointer,
            tol_m,
            &rooms_on_floor,
        );
    }
    if ui.input(|i| i.key_pressed(Key::Escape)) {
        ed.tools.cancel();
    }
    if response.hovered() {
        ui.ctx().set_cursor_icon(match ed.tools.tool {
            Tool::Select => CursorIcon::Default,
            Tool::Delete => CursorIcon::NotAllowed,
            _ => CursorIcon::Crosshair,
        });
    }

    // --- drawing --------------------------------------------------------------------------
    let Some(floor) = state.project.floor(floor_id) else {
        return;
    };
    let painter = painter.with_clip_rect(rect);
    let router_points: Vec<Pos2> = state
        .project
        .routers
        .iter()
        .filter(|r| r.floor == floor_id)
        .map(|r| ed.view.to_screen(rect, r.position))
        .collect();
    let room_labels = draw_plan(
        ui,
        &painter,
        rect,
        ed,
        &PlanInputs {
            floor,
            detected: &rooms_on_floor,
            selection: state.selection,
            routers: &router_points,
        },
    );
    draw_overlay(
        &painter,
        rect,
        ed,
        state,
        floor_id,
        &router_issues,
        &room_labels,
    );
    draw_tool_preview(&painter, rect, ed, floor, pointer, tol_m);
    draw_markers(&painter, rect, &ed.view, &ed.markers);
    if let (Some(legend), Some(layer)) = (&ed.legend, &ed.result_layer) {
        crate::ui::legend::paint(&painter, rect, legend, layer.hatch);
    }
    if ed.tools.wall_start.is_some() || !matches!(ed.tools.tool, Tool::Select) {
        // Keep the preview following the pointer even without clicks.
        ui.ctx().request_repaint();
    }
}

fn snapped(ed: &Editor, floor: &Floor, p: DVec2, tol_m: f64, exclude: Option<WallId>) -> DVec2 {
    snap(p, floor, ed.snap, tol_m, exclude)
}

fn interact(
    response: &egui::Response,
    ed: &mut Editor,
    state: &mut AppState,
    floor_id: FloorId,
    pointer: Option<DVec2>,
    tol_m: f64,
    detected: &[DetectedRoom],
) {
    let Some(p) = pointer else { return };
    let Some(floor) = state.project.floor(floor_id) else {
        return;
    };
    let tool = ed.tools.tool;
    let sp = snapped(ed, floor, p, tol_m, None);
    // Routers snap to the grid only: snapping to wall ends would put them inside walls.
    let rp = snap(
        p,
        floor,
        SnapConfig {
            endpoints: false,
            ..ed.snap
        },
        tol_m,
        None,
    );

    // Right click cancels the wall in progress (a right *drag* pans instead).
    if response.clicked_by(PointerButton::Secondary) {
        ed.tools.cancel();
        return;
    }

    match tool {
        Tool::Wall if response.clicked_by(PointerButton::Primary) => {
            if let Some((a, b)) = ed.tools.wall_click(sp) {
                let (mat, th) = (ed.wall_material, ed.wall_thickness_cm);
                let r = state.edit(|prj| prj.add_wall(floor_id, a, b, mat, th));
                if let Some(id) = report(state, r) {
                    state.selection = Selection::Wall(id);
                }
            }
        }
        Tool::Door | Tool::Window if response.clicked_by(PointerButton::Primary) => {
            let (kind, width, mat) = if tool == Tool::Door {
                (OpeningKind::Door, DOOR_WIDTH_M, Material::Wood)
            } else {
                (OpeningKind::Window, WINDOW_WIDTH_M, Material::Glass)
            };
            if let Some((wall, offset)) = opening_placement(floor, p, width, tol_m) {
                let th = mat.default_thickness_cm();
                let r = state.edit(|prj| {
                    prj.add_opening(floor_id, wall, kind, offset, width, mat, th, false)
                });
                if let Some(id) = report(state, r) {
                    state.selection = Selection::Opening(id);
                }
            }
        }
        Tool::Router if response.clicked_by(PointerButton::Primary) => {
            let entry = state
                .picked_entry
                .as_deref()
                .and_then(|id| state.catalog.find(id))
                .or_else(|| state.catalog.all().next());
            if let Some(entry) = entry {
                let spec = entry.to_spec();
                let name = format!(
                    "{} {}",
                    t("router.default_name"),
                    state.project.routers.len() + 1
                );
                let r = state.edit(|prj| {
                    prj.add_router(floor_id, name, rp, DEFAULT_ROUTER_HEIGHT_M, 0.0, spec)
                });
                if let Some(id) = report(state, r) {
                    state.selection = Selection::Router(id);
                }
            }
        }
        Tool::Delete if response.clicked_by(PointerButton::Primary) => {
            if let Some(id) = router_at(&state.project.routers, floor_id, p, tol_m) {
                state.edit(|prj| prj.remove_router(id));
                return;
            }
            match hit_test(floor, p, tol_m) {
                Some(Hit::Opening(id)) => {
                    state.edit(|prj| prj.remove_opening(floor_id, id));
                }
                Some(Hit::Wall(id) | Hit::WallEnd(id, _)) => {
                    state.edit(|prj| prj.remove_wall(floor_id, id));
                }
                None => {
                    if let Some(room) = named_room_at(floor, detected, p) {
                        state.edit(|prj| prj.remove_room(floor_id, room));
                    }
                }
            }
        }
        Tool::Select => interact_select(response, ed, state, floor_id, p, tol_m, detected),
        _ => {}
    }
}

fn named_room_at(
    floor: &Floor,
    detected: &[DetectedRoom],
    p: DVec2,
) -> Option<wavemap_core::RoomId> {
    let poly = &detected[rooms::room_at(detected, p)?].polygon;
    floor
        .rooms
        .iter()
        .find(|r| point_in_polygon(r.seed, poly))
        .map(|r| r.id)
}

fn interact_select(
    response: &egui::Response,
    ed: &mut Editor,
    state: &mut AppState,
    floor_id: FloorId,
    p: DVec2,
    tol_m: f64,
    detected: &[DetectedRoom],
) {
    if state.project.floor(floor_id).is_none() {
        return;
    }
    if response.drag_started_by(PointerButton::Primary) {
        let hit = state
            .project
            .floor(floor_id)
            .and_then(|floor| hit_test(floor, p, tol_m));
        let handle = match state.selection {
            Selection::Router(id) => state
                .project
                .router(id)
                .filter(|r| r.floor == floor_id)
                .map(|r| {
                    let h = r.position
                        + direction(r.rotation_deg) * (ROTATE_HANDLE_PX / ed.view.px_per_m);
                    (id, h)
                }),
            _ => None,
        };
        let router_drag = if let Some((id, h)) = handle
            && h.distance(p) <= tol_m * 1.2
        {
            Some(Drag::RouterRotate(id))
        } else if let Some(id) = router_at(&state.project.routers, floor_id, p, tol_m) {
            state.selection = Selection::Router(id);
            Some(Drag::Router(id))
        } else {
            None
        };
        ed.tools.drag = if router_drag.is_some() {
            router_drag
        } else {
            match hit {
                Some(Hit::WallEnd(id, end)) => {
                    state.selection = Selection::Wall(id);
                    Some(Drag::WallEnd(id, end))
                }
                Some(Hit::Wall(id)) => {
                    state.selection = Selection::Wall(id);
                    Some(Drag::Wall(id))
                }
                _ => None,
            }
        };
    }
    if response.dragged_by(PointerButton::Primary) {
        match ed.tools.drag {
            Some(Drag::WallEnd(id, end)) => {
                let target = state
                    .project
                    .floor(floor_id)
                    .map_or(p, |floor| snapped(ed, floor, p, tol_m, Some(id)));
                state.edit_coalesced(id.0, |prj| {
                    if let Some(w) = prj
                        .floor_mut_by_id(floor_id)
                        .and_then(|f| f.walls.iter_mut().find(|w| w.id == id))
                    {
                        match end {
                            End::A => w.a = target,
                            End::B => w.b = target,
                        }
                    }
                });
            }
            Some(Drag::Wall(id)) => {
                let d = response.drag_delta();
                let delta = DVec2::new(
                    f64::from(d.x) / ed.view.px_per_m,
                    -f64::from(d.y) / ed.view.px_per_m,
                );
                state.edit_coalesced(id.0, |prj| {
                    if let Some(w) = prj
                        .floor_mut_by_id(floor_id)
                        .and_then(|f| f.walls.iter_mut().find(|w| w.id == id))
                    {
                        w.a += delta;
                        w.b += delta;
                    }
                });
            }
            Some(Drag::Router(id)) => {
                let target = state.project.floor(floor_id).map_or(p, |floor| {
                    snap(
                        p,
                        floor,
                        SnapConfig {
                            endpoints: false,
                            ..ed.snap
                        },
                        tol_m,
                        None,
                    )
                });
                state.edit_coalesced(id.0, |prj| {
                    if let Some(r) = prj.routers.iter_mut().find(|r| r.id == id) {
                        r.position = target;
                    }
                });
            }
            Some(Drag::RouterRotate(id)) => {
                let angle = state
                    .project
                    .router(id)
                    .and_then(|r| rotation_towards(r.position, p));
                if let Some(angle) = angle {
                    state.edit_coalesced(id.0.wrapping_mul(32).wrapping_add(9), |prj| {
                        if let Some(r) = prj.routers.iter_mut().find(|r| r.id == id) {
                            r.rotation_deg = angle;
                        }
                    });
                }
            }
            None => {}
        }
    }
    if response.drag_stopped() {
        ed.tools.drag = None;
        state.end_gesture();
    }
    let Some(floor) = state.project.floor(floor_id) else {
        return;
    };
    if response.clicked_by(PointerButton::Primary) {
        if let Some(id) = router_at(&state.project.routers, floor_id, p, tol_m) {
            state.selection = Selection::Router(id);
            return;
        }
        state.selection = match hit_test(floor, p, tol_m) {
            Some(Hit::Opening(id)) => Selection::Opening(id),
            Some(Hit::Wall(id) | Hit::WallEnd(id, _)) => Selection::Wall(id),
            None => match rooms::room_at(detected, p) {
                Some(_) => match named_room_at(floor, detected, p) {
                    // The click itself is inside the room by construction.
                    Some(id) => Selection::Room(id),
                    None => Selection::UnnamedRoom(p),
                },
                None => Selection::None,
            },
        };
    }
}

// ---------------------------------------------------------------------------------------------
// Drawing
// ---------------------------------------------------------------------------------------------

fn draw_grid(ui: &Ui, painter: &egui::Painter, rect: Rect, view: &View) {
    let step = grid_step_m(view.px_per_m);
    let lo = view.to_world(rect, rect.left_bottom());
    let hi = view.to_world(rect, rect.right_top());
    let base = ui.visuals().weak_text_color().gamma_multiply(0.25);
    let major = ui.visuals().weak_text_color().gamma_multiply(0.5);
    let mut x = (lo.x / step).floor() * step;
    while x <= hi.x {
        let n = (x / step).round() as i64;
        let on_major = n % 5 == 0;
        let sx = view.to_screen(rect, DVec2::new(x, 0.0)).x;
        painter.line_segment(
            [Pos2::new(sx, rect.top()), Pos2::new(sx, rect.bottom())],
            Stroke::new(1.0, if on_major { major } else { base }),
        );
        x += step;
    }
    let mut y = (lo.y / step).floor() * step;
    while y <= hi.y {
        let n = (y / step).round() as i64;
        let on_major = n % 5 == 0;
        let sy = view.to_screen(rect, DVec2::new(0.0, y)).y;
        painter.line_segment(
            [Pos2::new(rect.left(), sy), Pos2::new(rect.right(), sy)],
            Stroke::new(1.0, if on_major { major } else { base }),
        );
        y += step;
    }
    // Origin axes.
    let o = view.to_screen(rect, DVec2::ZERO);
    let axis = Stroke::new(1.5, Color32::from_rgb(120, 120, 200));
    painter.line_segment(
        [Pos2::new(o.x, rect.top()), Pos2::new(o.x, rect.bottom())],
        axis,
    );
    painter.line_segment(
        [Pos2::new(rect.left(), o.y), Pos2::new(rect.right(), o.y)],
        axis,
    );
}

fn is_convex(poly: &[DVec2]) -> bool {
    let n = poly.len();
    n >= 3
        && (0..n).all(|i| {
            let (a, b, c) = (poly[i], poly[(i + 1) % n], poly[(i + 2) % n]);
            (b - a).perp_dot(c - b) >= -1e-9
        })
}

/// What the plan drawing needs besides the canvas.
struct PlanInputs<'a> {
    floor: &'a Floor,
    detected: &'a [DetectedRoom],
    selection: Selection,
    /// Screen positions of the routers of the floor (room labels keep clear of them).
    routers: &'a [Pos2],
}

/// Draws grid, heatmap, rooms, walls and openings. Returns the screen boxes of the room labels.
fn draw_plan(
    ui: &Ui,
    painter: &egui::Painter,
    rect: Rect,
    ed: &Editor,
    input: &PlanInputs,
) -> Vec<Rect> {
    let PlanInputs {
        floor,
        detected,
        selection,
        routers,
    } = *input;
    let mut label_rects = Vec::new();
    let view = &ed.view;
    if ed.show_grid {
        draw_grid(ui, painter, rect, view);
    }
    if let Some(layer) = &ed.result_layer {
        draw_result(painter, rect, view, layer);
    }
    let accent = ui.visuals().selection.bg_fill;
    // Over a heatmap no fill may change its colours: rooms get only an outline when selected,
    // and labels a dark halo to stay readable on every colour of the scale.
    let over_result = ed.result_layer.is_some();

    // Rooms: faint fill (convex ones), outline, label.
    for (i, room) in detected.iter().enumerate() {
        let pts: Vec<Pos2> = room
            .polygon
            .iter()
            .map(|&p| view.to_screen(rect, p))
            .collect();
        let named = floor
            .rooms
            .iter()
            .find(|r| point_in_polygon(r.seed, &room.polygon));
        let selected = match selection {
            Selection::Room(id) => named.is_some_and(|r| r.id == id),
            Selection::UnnamedRoom(p) => rooms::room_at(detected, p) == Some(i),
            _ => false,
        };
        let fill = if selected {
            accent.gamma_multiply(0.5)
        } else if named.is_some() {
            Color32::from_rgba_unmultiplied(80, 160, 120, 28)
        } else {
            Color32::from_rgba_unmultiplied(120, 120, 120, 14)
        };
        if over_result {
            if selected {
                painter.add(Shape::closed_line(pts.clone(), Stroke::new(2.5, accent)));
            }
        } else if is_convex(&room.polygon) {
            painter.add(Shape::convex_polygon(pts.clone(), fill, Stroke::NONE));
        } else if selected {
            painter.add(Shape::closed_line(pts.clone(), Stroke::new(2.0, accent)));
        }
        let label = match named {
            Some(r) => r.name.clone(),
            None => t("canvas.unnamed_room"),
        };
        let centroid = polygon_centroid(&room.polygon);
        let pos = view.to_screen(rect, centroid);
        let text = format!("{label}\n{:.1} m²", room.area_m2);
        let size = painter
            .layout_no_wrap(text.clone(), FontId::proportional(12.0), Color32::WHITE)
            .size();
        let pos = room_label_pos(pos, size, routers);
        if over_result {
            label_rects.push(boxed_label(
                painter,
                pos,
                Align2::CENTER_CENTER,
                text,
                12.0,
                Color32::WHITE,
            ));
        } else {
            label_rects.push(painter.text(
                pos,
                Align2::CENTER_CENTER,
                text,
                FontId::proportional(12.0),
                ui.visuals().text_color().gamma_multiply(0.7),
            ));
        }
    }

    // Walls.
    for w in &floor.walls {
        let (a, b) = (view.to_screen(rect, w.a), view.to_screen(rect, w.b));
        let px = ((w.thickness_cm / 100.0 * view.px_per_m) as f32).max(2.0);
        if matches!(selection, Selection::Wall(id) if id == w.id) {
            painter.line_segment([a, b], Stroke::new(px + 6.0, accent));
        }
        painter.line_segment([a, b], Stroke::new(px, material_color(w.material)));
    }

    // Openings, drawn over their wall.
    for o in &floor.openings {
        let Some(w) = floor.walls.iter().find(|w| w.id == o.wall) else {
            continue;
        };
        let Some(dir) = (w.b - w.a).try_normalize() else {
            continue;
        };
        let (start, end) = (w.a + dir * o.offset_m, w.a + dir * (o.offset_m + o.width_m));
        let (sa, sb) = (view.to_screen(rect, start), view.to_screen(rect, end));
        // The opening cuts a clearly visible gap in the wall (as wide as the wall), then the leaf
        // or pane is drawn inside it.
        let wall_px = ((w.thickness_cm / 100.0 * view.px_per_m) as f32).max(2.0);
        let gap_px = wall_px + 4.0;
        if matches!(selection, Selection::Opening(id) if id == o.id) {
            painter.line_segment([sa, sb], Stroke::new(gap_px + 6.0, accent));
        }
        painter.line_segment([sa, sb], Stroke::new(gap_px, ui.visuals().extreme_bg_color));
        let color = material_color(o.material);
        match o.kind {
            OpeningKind::Door => {
                // Leaf hinged at `start`, drawn closed (along the wall) or open (90 degrees),
                // plus the quarter-circle swing.
                let normal = DVec2::new(-dir.y, dir.x);
                let leaf_end = if o.open {
                    start + normal * o.width_m
                } else {
                    end
                };
                painter.line_segment(
                    [sa, view.to_screen(rect, leaf_end)],
                    Stroke::new(3.0, color),
                );
                let arc: Vec<Pos2> = (0..=12)
                    .map(|i| {
                        let a = std::f64::consts::FRAC_PI_2 * f64::from(i) / 12.0;
                        let d = dir * a.cos() + normal * a.sin();
                        view.to_screen(rect, start + d * o.width_m)
                    })
                    .collect();
                painter.add(Shape::line(
                    arc,
                    Stroke::new(1.0, ui.visuals().weak_text_color()),
                ));
            }
            OpeningKind::Window => {
                painter.line_segment([sa, sb], Stroke::new(wall_px, color));
                painter.line_segment([sa, sb], Stroke::new(1.5, Color32::WHITE));
                for p in [sa, sb] {
                    painter.circle_filled(p, 2.0, Color32::WHITE);
                }
            }
        }
    }

    // Handles of the selected wall.
    if let Selection::Wall(id) = selection {
        if let Some(w) = floor.walls.iter().find(|w| w.id == id) {
            for p in [w.a, w.b] {
                let c = view.to_screen(rect, p);
                painter.circle_filled(c, 5.0, Color32::WHITE);
                painter.circle_stroke(c, 5.0, Stroke::new(2.0, accent));
            }
        }
    }
    label_rects
}

/// Heatmap (faded when stale) and dead-zone hatching. The hatching texture repeats in screen
/// space, so its lines keep the same spacing at every zoom and join across cells.
/// Measurement markers: a white disc with a dark outline (readable on every colour of the
/// heatmap); after a fit, the error of the calibrated model is written next to it, and
/// validation points are drawn as rings. The number carries the information, not the colour.
fn draw_markers(
    painter: &egui::Painter,
    rect: Rect,
    view: &View,
    markers: &[crate::calib::MeasurementMarker],
) {
    const R: f32 = 4.5;
    let dark = Color32::from_rgb(20, 20, 20);
    for m in markers {
        let c = view.to_screen(rect, m.position);
        if !rect.expand(R).contains(c) {
            continue;
        }
        if m.validation {
            painter.circle_stroke(c, R, Stroke::new(3.0, dark));
            painter.circle_stroke(c, R, Stroke::new(1.5, Color32::WHITE));
        } else {
            painter.circle(c, R, Color32::WHITE, Stroke::new(1.5, dark));
        }
        if let Some(e) = m.error_db {
            let text = format!("{e:+.0}");
            let pos = c + Vec2::new(R + 2.0, -R - 1.0);
            for d in [Vec2::new(1.0, 1.0), Vec2::new(-1.0, -1.0)] {
                painter.text(
                    pos + d,
                    Align2::LEFT_BOTTOM,
                    &text,
                    FontId::proportional(11.0),
                    dark,
                );
            }
            painter.text(
                pos,
                Align2::LEFT_BOTTOM,
                &text,
                FontId::proportional(11.0),
                Color32::WHITE,
            );
        }
    }
}

fn draw_result(painter: &egui::Painter, rect: Rect, view: &View, layer: &crate::jobs::ResultLayer) {
    let r = Rect::from_two_pos(
        view.to_screen(rect, layer.origin),
        view.to_screen(rect, layer.origin + layer.size_m),
    );
    let tint = if layer.stale {
        Color32::from_white_alpha(110)
    } else {
        Color32::WHITE
    };
    painter.image(
        layer.texture,
        r,
        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
        tint,
    );
    let tile = crate::results::HATCH_TILE_PX as f32;
    let mut mesh = egui::Mesh::with_texture(layer.hatch);
    for &(lo, hi) in layer.dead.iter() {
        let q = Rect::from_two_pos(view.to_screen(rect, lo), view.to_screen(rect, hi));
        if !q.intersects(rect) {
            continue;
        }
        let uv = Rect::from_min_max(
            (q.min.to_vec2() / tile).to_pos2(),
            (q.max.to_vec2() / tile).to_pos2(),
        );
        mesh.add_rect_with_uv(q, uv, tint);
    }
    painter.add(Shape::mesh(mesh));
}

fn polygon_centroid(poly: &[DVec2]) -> DVec2 {
    let area = polygon_signed_area(poly);
    if area.abs() < 1e-12 || poly.len() < 3 {
        return poly.first().copied().unwrap_or_default();
    }
    let (mut cx, mut cy) = (0.0, 0.0);
    for i in 0..poly.len() {
        let (p, q) = (poly[i], poly[(i + 1) % poly.len()]);
        let cross = p.perp_dot(q);
        cx += (p.x + q.x) * cross;
        cy += (p.y + q.y) * cross;
    }
    DVec2::new(cx, cy) / (6.0 * area)
}

/// Overlay layer: routers and, later, results.
fn draw_overlay(
    painter: &egui::Painter,
    rect: Rect,
    ed: &Editor,
    state: &AppState,
    floor_id: FloorId,
    issues: &[(RouterId, Severity)],
    room_labels: &[Rect],
) {
    let view = ed.view;
    let over_result = ed.result_layer.is_some();
    let mut taken: Vec<Rect> = room_labels.to_vec();
    for r in state.project.routers.iter().filter(|r| r.floor == floor_id) {
        let c = view.to_screen(rect, r.position);
        let color = match issues
            .iter()
            .filter(|(id, _)| *id == r.id)
            .map(|(_, s)| *s)
            .max_by_key(|s| matches!(s, Severity::Error))
        {
            Some(Severity::Error) => Color32::from_rgb(220, 70, 60),
            Some(Severity::Warning) => Color32::from_rgb(220, 160, 30),
            None => Color32::from_rgb(40, 120, 220),
        };
        // Direction wedge of a directional antenna (beamwidth), in screen space (Y flipped).
        if let AntennaPattern::Directional { beamwidth_deg, .. } = r.spec.pattern {
            let reach = 46.0_f32;
            let steps = 12;
            let mut pts = vec![c];
            for k in 0..=steps {
                let a = r.rotation_deg - beamwidth_deg / 2.0
                    + beamwidth_deg * f64::from(k) / f64::from(steps);
                let d = direction(a);
                pts.push(c + Vec2::new(d.x as f32, -d.y as f32) * reach);
            }
            painter.add(Shape::convex_polygon(
                pts,
                color.gamma_multiply(0.18),
                Stroke::NONE,
            ));
        }
        let dir = direction(r.rotation_deg);
        let dir_s = Vec2::new(dir.x as f32, -dir.y as f32);
        painter.line_segment([c, c + dir_s * 16.0], Stroke::new(2.5, color));
        painter.circle_filled(c, ROUTER_R, color);
        painter.circle_stroke(c, ROUTER_R, Stroke::new(2.0, Color32::WHITE));
        // The name goes where it covers no room label nor another router name (D5).
        let size = painter
            .layout_no_wrap(r.name.clone(), FontId::proportional(12.0), color)
            .size()
            + Vec2::splat(2.0 * LABEL_PAD);
        let (anchor, align) = router_label_place(c, size, &taken);
        let drawn = if over_result {
            boxed_label(painter, anchor, align, r.name.clone(), 12.0, Color32::WHITE)
        } else {
            painter.text(anchor, align, &r.name, FontId::proportional(12.0), color)
        };
        taken.push(drawn.expand(LABEL_PAD));
        if state.selection == Selection::Router(r.id) {
            painter.circle_stroke(c, 11.0, Stroke::new(1.5, ed_accent()));
            let h = c + dir_s * ROTATE_HANDLE_PX as f32;
            painter.line_segment([c + dir_s * 16.0, h], Stroke::new(1.0, ed_accent()));
            painter.circle_filled(h, 5.0, Color32::WHITE);
            painter.circle_stroke(h, 5.0, Stroke::new(1.5, ed_accent()));
        }
    }
}

/// Radius of the router symbol (points).
const ROUTER_R: f32 = 7.0;
/// Padding of a boxed label (points).
const LABEL_PAD: f32 = 3.0;
/// Background of a label drawn over the heatmap: dark enough for white text on every colour of
/// the scale (contrast checked by `t73_boxed_labels_are_readable_on_every_colour`).
const LABEL_BG: Color32 = Color32::from_black_alpha(185);

/// Text on a dark rounded box, for labels drawn over the heatmap. Returns the box.
fn boxed_label(
    painter: &egui::Painter,
    pos: Pos2,
    align: Align2,
    text: String,
    size: f32,
    color: Color32,
) -> Rect {
    let galley = painter.layout_no_wrap(text, FontId::proportional(size), color);
    let text_rect = align.anchor_size(pos, galley.size());
    let bg = text_rect.expand(LABEL_PAD);
    painter.rect_filled(bg, 4.0, LABEL_BG);
    painter.galley(text_rect.min, galley, color);
    bg
}

/// Where to write the name of a router drawn at `c` so that a label of `size` covers none of
/// `taken`: right-above (the usual place), above, below, left; the first free one, else the
/// usual one. Deterministic: same input, same place.
fn router_label_place(c: Pos2, size: Vec2, taken: &[Rect]) -> (Pos2, Align2) {
    let usual = (c + Vec2::new(10.0, -10.0), Align2::LEFT_BOTTOM);
    let free = |(p, a): &(Pos2, Align2)| {
        let r = a.anchor_size(*p, size);
        !taken.iter().any(|t| t.intersects(r))
    };
    if free(&usual) {
        return usual;
    }
    // Then further and further away, every direction at each distance.
    for gap in [12.0, 24.0, 36.0, 48.0] {
        let candidates = [
            (c + Vec2::new(0.0, -gap), Align2::CENTER_BOTTOM),
            (c + Vec2::new(0.0, gap), Align2::CENTER_TOP),
            (c + Vec2::new(-gap, 0.0), Align2::RIGHT_CENTER),
            (c + Vec2::new(gap, 0.0), Align2::LEFT_CENTER),
        ];
        if let Some(found) = candidates.into_iter().find(free) {
            return found;
        }
    }
    usual
}

/// Centre of a room label at `pos` (screen) that does not sit on a router drawn in `routers`:
/// moved below the router when the router symbol would cover the text.
fn room_label_pos(pos: Pos2, size: Vec2, routers: &[Pos2]) -> Pos2 {
    let r = Align2::CENTER_CENTER
        .anchor_size(pos, size)
        .expand(ROUTER_R + 2.0);
    match routers.iter().find(|c| r.contains(**c)) {
        Some(c) => Pos2::new(pos.x, c.y + ROUTER_R + 6.0 + size.y / 2.0),
        None => pos,
    }
}

fn ed_accent() -> Color32 {
    Color32::from_rgb(60, 130, 240)
}

fn draw_tool_preview(
    painter: &egui::Painter,
    rect: Rect,
    ed: &Editor,
    floor: &Floor,
    pointer: Option<DVec2>,
    tol_m: f64,
) {
    let Some(p) = pointer else { return };
    let view = &ed.view;
    match ed.tools.tool {
        Tool::Wall => {
            let sp = snap(p, floor, ed.snap, tol_m, None);
            let c = view.to_screen(rect, sp);
            painter.circle_stroke(c, 5.0, Stroke::new(1.5, Color32::from_rgb(230, 150, 30)));
            if let Some(a) = ed.tools.wall_start {
                let sa = view.to_screen(rect, a);
                painter.line_segment(
                    [sa, c],
                    Stroke::new(
                        ((ed.wall_thickness_cm / 100.0 * view.px_per_m) as f32).max(2.0),
                        material_color(ed.wall_material).gamma_multiply(0.6),
                    ),
                );
                painter.text(
                    (sa + c.to_vec2()) / 2.0 + Vec2::new(0.0, -12.0),
                    Align2::CENTER_BOTTOM,
                    format!("{:.2} m", a.distance(sp)),
                    FontId::monospace(12.0),
                    Color32::from_rgb(230, 150, 30),
                );
            }
        }
        Tool::Router => {
            let rp = snap(
                p,
                floor,
                SnapConfig {
                    endpoints: false,
                    ..ed.snap
                },
                tol_m,
                None,
            );
            let c = view.to_screen(rect, rp);
            painter.circle_stroke(c, 8.0, Stroke::new(1.5, Color32::from_rgb(40, 120, 220)));
        }
        Tool::Door | Tool::Window => {
            let width = if ed.tools.tool == Tool::Door {
                DOOR_WIDTH_M
            } else {
                WINDOW_WIDTH_M
            };
            if let Some((wall, offset)) = opening_placement(floor, p, width, tol_m) {
                if let Some(w) = floor.walls.iter().find(|w| w.id == wall) {
                    if let Some(dir) = (w.b - w.a).try_normalize() {
                        let (s, e) = (w.a + dir * offset, w.a + dir * (offset + width));
                        painter.line_segment(
                            [view.to_screen(rect, s), view.to_screen(rect, e)],
                            Stroke::new(6.0, Color32::from_rgb(230, 150, 30).gamma_multiply(0.7)),
                        );
                    }
                }
            }
        }
        Tool::Select | Tool::Delete => {}
    }
}

#[cfg(test)]
mod tests {
    use crate::ui::colormap::color_at;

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

    /// `LABEL_BG` composited over an opaque `under`.
    fn over(under: Color32) -> Color32 {
        let a = f32::from(LABEL_BG.a()) / 255.0;
        let mix = |u: u8| (f32::from(u) * (1.0 - a)).round() as u8;
        Color32::from_rgb(mix(under.r()), mix(under.g()), mix(under.b()))
    }

    /// T73: white text on the label box passes WCAG AA (4.5:1) over every colour of the scale
    /// and over both theme backgrounds.
    #[test]
    fn t73_boxed_labels_are_readable_on_every_colour() {
        let mut unders: Vec<Color32> = (0..=20).map(|i| color_at(i as f32 / 20.0)).collect();
        unders.extend([
            Color32::WHITE,
            Color32::BLACK,
            Color32::from_rgb(248, 248, 248),
        ]);
        for u in unders {
            let bg = luminance(over(u));
            let ratio = (luminance(Color32::WHITE) + 0.05) / (bg + 0.05);
            assert!(ratio >= 4.5, "contrast {ratio:.2} over {u:?}");
        }
    }

    /// T73: a room label is moved below a router that would cover it.
    #[test]
    fn t73_room_label_moves_off_the_router() {
        let size = Vec2::new(80.0, 30.0);
        let pos = Pos2::new(100.0, 100.0);
        assert_eq!(room_label_pos(pos, size, &[Pos2::new(300.0, 300.0)]), pos);
        let moved = room_label_pos(pos, size, &[pos]);
        assert_eq!(moved.x, pos.x);
        let r = Align2::CENTER_CENTER.anchor_size(moved, size);
        assert!(r.min.y > pos.y + ROUTER_R, "{r:?}");
    }

    /// T73: the router name moves away from a room label it would cover.
    #[test]
    fn t73_router_label_avoids_room_labels() {
        let c = Pos2::new(100.0, 100.0);
        let size = Vec2::new(50.0, 16.0);
        // Nothing around: the usual place, right-above.
        let (p, a) = router_label_place(c, size, &[]);
        assert_eq!((p, a), (c + Vec2::new(10.0, -10.0), Align2::LEFT_BOTTOM));
        // A room label right-above and above: the name goes below.
        let room = Rect::from_min_max(Pos2::new(60.0, 60.0), Pos2::new(180.0, 95.0));
        let (p, a) = router_label_place(c, size, &[room]);
        assert_eq!(a, Align2::CENTER_TOP);
        assert!(!a.anchor_size(p, size).intersects(room));
        // A two-line room label centred on the router: the name goes further out, clear of it.
        let centred = Rect::from_center_size(c, Vec2::new(80.0, 30.0));
        let (p, a) = router_label_place(c, size, &[centred]);
        assert!(!a.anchor_size(p, size).intersects(centred), "{p:?} {a:?}");
        // Everything taken: the usual place.
        let all = Rect::from_center_size(c, Vec2::splat(400.0));
        assert_eq!(router_label_place(c, size, &[all]).1, Align2::LEFT_BOTTOM);
    }

    use super::*;

    fn rect() -> Rect {
        Rect::from_min_size(Pos2::new(100.0, 50.0), Vec2::new(800.0, 600.0))
    }

    #[test]
    fn world_screen_round_trip_flips_y() {
        let v = View::default();
        let r = rect();
        let w = DVec2::new(3.2, 1.7);
        let s = v.to_screen(r, w);
        let back = v.to_world(r, s);
        assert!(back.distance(w) < 1e-4);
        // Higher world Y is higher on screen (smaller screen Y).
        assert!(v.to_screen(r, DVec2::new(3.2, 5.0)).y < s.y);
    }

    #[test]
    fn zoom_keeps_anchor_fixed() {
        let mut v = View::default();
        let r = rect();
        let anchor = Pos2::new(300.0, 200.0);
        let before = v.to_world(r, anchor);
        v.zoom_at(r, anchor, 1.7);
        let after = v.to_world(r, anchor);
        assert!(before.distance(after) < 1e-6);
    }

    #[test]
    fn zoom_is_clamped() {
        let mut v = View::default();
        let r = rect();
        for _ in 0..100 {
            v.zoom_at(r, r.center(), 2.0);
        }
        assert!(v.px_per_m <= MAX_SCALE);
        for _ in 0..200 {
            v.zoom_at(r, r.center(), 0.5);
        }
        assert!(v.px_per_m >= MIN_SCALE);
    }

    #[test]
    fn grid_step_grows_when_zooming_out() {
        assert!(grid_step_m(200.0) < grid_step_m(10.0));
        assert!(grid_step_m(0.1) >= 50.0);
    }

    #[test]
    fn convexity_and_centroid() {
        let sq = [
            DVec2::new(0.0, 0.0),
            DVec2::new(4.0, 0.0),
            DVec2::new(4.0, 2.0),
            DVec2::new(0.0, 2.0),
        ];
        assert!(is_convex(&sq));
        assert!(polygon_centroid(&sq).distance(DVec2::new(2.0, 1.0)) < 1e-9);
        let l = [
            DVec2::new(0.0, 0.0),
            DVec2::new(4.0, 0.0),
            DVec2::new(4.0, 1.0),
            DVec2::new(1.0, 1.0),
            DVec2::new(1.0, 4.0),
            DVec2::new(0.0, 4.0),
        ];
        assert!(!is_convex(&l));
    }
}
