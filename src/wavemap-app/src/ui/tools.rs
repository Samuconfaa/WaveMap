//! Editing tools: pure geometry helpers (snap, hit-testing, opening placement) and the small
//! state machine of the drawing tools. Everything here works in **world metres** with `glam`
//! vectors, so it is unit-tested without a UI. The canvas converts pixel tolerances to metres.

use glam::DVec2;
use wavemap_core::geometry::{point_segment_distance, project_param};
use wavemap_core::{Floor, FloorId, OpeningId, RouterId, RouterInstance, WallId};

/// The active tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tool {
    /// Select and move things.
    #[default]
    Select,
    /// Draw walls.
    Wall,
    /// Place doors.
    Door,
    /// Place windows.
    Window,
    /// Place routers.
    Router,
    /// Delete what is clicked.
    Delete,
}

impl Tool {
    /// All tools, in toolbar order.
    pub const ALL: [Tool; 6] = [
        Tool::Select,
        Tool::Wall,
        Tool::Door,
        Tool::Window,
        Tool::Router,
        Tool::Delete,
    ];

    /// i18n key of the tool name.
    pub const fn i18n_key(self) -> &'static str {
        match self {
            Tool::Select => "tool.select",
            Tool::Wall => "tool.wall",
            Tool::Door => "tool.door",
            Tool::Window => "tool.window",
            Tool::Router => "tool.router",
            Tool::Delete => "tool.delete",
        }
    }

    /// i18n key of the hint shown while the tool is active.
    pub const fn hint_key(self) -> &'static str {
        match self {
            Tool::Select => "tool.select.hint",
            Tool::Wall => "tool.wall.hint",
            Tool::Door => "tool.door.hint",
            Tool::Window => "tool.window.hint",
            Tool::Router => "tool.router.hint",
            Tool::Delete => "tool.delete.hint",
        }
    }
}

/// Snapping options.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SnapConfig {
    /// Snap to the grid.
    pub grid: bool,
    /// Grid step in metres.
    pub grid_m: f64,
    /// Snap to the end points of existing walls.
    pub endpoints: bool,
}

impl Default for SnapConfig {
    fn default() -> Self {
        Self {
            grid: true,
            grid_m: 0.1,
            endpoints: true,
        }
    }
}

/// Snaps `p`: first to a nearby wall end point (within `tol_m`), then to the grid. Angles are
/// never constrained (free angles). The end points of the wall `exclude` (the one being dragged)
/// are ignored.
pub fn snap(
    p: DVec2,
    floor: &Floor,
    cfg: SnapConfig,
    tol_m: f64,
    exclude: Option<WallId>,
) -> DVec2 {
    if cfg.endpoints {
        let best = floor
            .walls
            .iter()
            .filter(|w| Some(w.id) != exclude)
            .flat_map(|w| [w.a, w.b])
            .map(|e| (e.distance(p), e))
            .filter(|(d, _)| *d <= tol_m)
            .min_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((_, e)) = best {
            return e;
        }
    }
    if cfg.grid && cfg.grid_m > 0.0 {
        return (p / cfg.grid_m).round() * cfg.grid_m;
    }
    p
}

/// Which end of a wall.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    /// End `a`.
    A,
    /// End `b`.
    B,
}

/// What a click or hover landed on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Hit {
    /// An opening.
    Opening(OpeningId),
    /// An end point of a wall.
    WallEnd(WallId, End),
    /// A wall body.
    Wall(WallId),
}

/// Centre of an opening on its wall, if the wall exists.
pub fn opening_center(floor: &Floor, opening: OpeningId) -> Option<DVec2> {
    let o = floor.openings.iter().find(|o| o.id == opening)?;
    let w = floor.walls.iter().find(|w| w.id == o.wall)?;
    let len = w.length_m();
    if len <= 0.0 {
        return None;
    }
    let t = (o.offset_m + o.width_m / 2.0) / len;
    Some(w.a + (w.b - w.a) * t)
}

/// Finds the object under `p` with a tolerance of `tol_m`. Priority: openings, then wall end
/// points, then wall bodies (the closest one wins).
pub fn hit_test(floor: &Floor, p: DVec2, tol_m: f64) -> Option<Hit> {
    let opening = floor
        .openings
        .iter()
        .filter_map(|o| {
            let c = opening_center(floor, o.id)?;
            let w = floor.walls.iter().find(|w| w.id == o.wall)?;
            let dir = (w.b - w.a).try_normalize()?;
            let half = dir * (o.width_m / 2.0);
            Some((point_segment_distance(p, c - half, c + half), o.id))
        })
        .filter(|(d, _)| *d <= tol_m)
        .min_by(|a, b| a.0.total_cmp(&b.0));
    if let Some((_, id)) = opening {
        return Some(Hit::Opening(id));
    }
    let end = floor
        .walls
        .iter()
        .flat_map(|w| [(w.a, w.id, End::A), (w.b, w.id, End::B)])
        .map(|(e, id, end)| (e.distance(p), id, end))
        .filter(|(d, _, _)| *d <= tol_m)
        .min_by(|a, b| a.0.total_cmp(&b.0));
    if let Some((_, id, end)) = end {
        return Some(Hit::WallEnd(id, end));
    }
    floor
        .walls
        .iter()
        .map(|w| (point_segment_distance(p, w.a, w.b), w.id))
        .filter(|(d, _)| *d <= tol_m)
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, id)| Hit::Wall(id))
}

/// Where a door or window of `width_m` would go if placed at `p`: the closest wall within
/// `tol_m` and the offset (from end `a`) that centres the opening on `p`, clamped so the opening
/// stays on the wall when the wall is long enough. Walls shorter than the opening are skipped.
pub fn opening_placement(
    floor: &Floor,
    p: DVec2,
    width_m: f64,
    tol_m: f64,
) -> Option<(WallId, f64)> {
    floor
        .walls
        .iter()
        .filter(|w| w.length_m() >= width_m)
        .map(|w| (point_segment_distance(p, w.a, w.b), w))
        .filter(|(d, _)| *d <= tol_m)
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, w)| {
            let len = w.length_m();
            let centre = project_param(p, w.a, w.b).clamp(0.0, 1.0) * len;
            let offset = (centre - width_m / 2.0).clamp(0.0, len - width_m);
            (w.id, offset)
        })
}

/// Distance of the rotation handle from the router centre, in screen pixels.
pub const ROTATE_HANDLE_PX: f64 = 30.0;

/// The router of `floor` under `p` (closest within `tol_m`).
pub fn router_at(
    routers: &[RouterInstance],
    floor: FloorId,
    p: DVec2,
    tol_m: f64,
) -> Option<RouterId> {
    routers
        .iter()
        .filter(|r| r.floor == floor)
        .map(|r| (r.position.distance(p), r.id))
        .filter(|(d, _)| *d <= tol_m)
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, id)| id)
}

/// Unit vector of an orientation in degrees counter-clockwise from +X.
pub fn direction(rotation_deg: f64) -> DVec2 {
    let r = rotation_deg.to_radians();
    DVec2::new(r.cos(), r.sin())
}

/// Orientation (whole degrees, in `(-180, 180]`) that points from `center` towards `p`; `None`
/// if `p` is on the centre.
pub fn rotation_towards(center: DVec2, p: DVec2) -> Option<f64> {
    let d = p - center;
    (d.length() > 1e-9).then(|| d.y.atan2(d.x).to_degrees().round())
}

/// Default width of a new door in metres.
pub const DOOR_WIDTH_M: f64 = 0.9;
/// Default width of a new window in metres.
pub const WINDOW_WIDTH_M: f64 = 1.2;

/// Shortest wall the drawing tool will create (shorter ones are treated as an accidental click).
pub const MIN_WALL_M: f64 = 0.05;

/// What a drag in Select mode is moving.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Drag {
    /// One end point of a wall.
    WallEnd(WallId, End),
    /// A whole wall, moved by the pointer delta.
    Wall(WallId),
    /// A router, moved to the pointer.
    Router(RouterId),
    /// The orientation of a router, set by the rotation handle.
    RouterRotate(RouterId),
}

/// Transient state of the tools.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ToolState {
    /// Active tool.
    pub tool: Tool,
    /// Start of the wall being drawn (the wall tool is a click-click state machine).
    pub wall_start: Option<DVec2>,
    /// Active drag in Select mode.
    pub drag: Option<Drag>,
}

impl ToolState {
    /// Switches tool, abandoning any half-drawn wall or drag.
    pub fn set_tool(&mut self, tool: Tool) {
        self.tool = tool;
        self.wall_start = None;
        self.drag = None;
    }

    /// Cancels the current gesture (Esc / right click).
    pub fn cancel(&mut self) {
        self.wall_start = None;
        self.drag = None;
    }

    /// Wall-tool click at `p`. Returns the wall to create, if this click completes one. Clicking
    /// again continues the chain from the new end point, so closed loops are quick to draw.
    pub fn wall_click(&mut self, p: DVec2) -> Option<(DVec2, DVec2)> {
        match self.wall_start {
            None => {
                self.wall_start = Some(p);
                None
            }
            Some(a) if a.distance(p) < MIN_WALL_M => None,
            Some(a) => {
                self.wall_start = Some(p);
                Some((a, p))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wavemap_core::fixtures::apartment_2br;

    fn floor() -> Floor {
        apartment_2br().floors.remove(0)
    }

    #[test]
    fn router_hit_and_rotation() {
        let mut prj = apartment_2br();
        let f = prj.floors[0].id;
        let id = prj
            .add_router(
                f,
                "r",
                v(2.0, 2.0),
                1.5,
                0.0,
                wavemap_core::RouterSpec::generic(),
            )
            .unwrap();
        assert_eq!(router_at(&prj.routers, f, v(2.1, 2.0), 0.2), Some(id));
        assert_eq!(router_at(&prj.routers, f, v(3.0, 2.0), 0.2), None);
        assert_eq!(rotation_towards(v(2.0, 2.0), v(2.0, 5.0)), Some(90.0));
        assert_eq!(rotation_towards(v(2.0, 2.0), v(0.0, 2.0)), Some(180.0));
        assert_eq!(rotation_towards(v(2.0, 2.0), v(2.0, 2.0)), None);
        let d = direction(90.0);
        assert!(d.x.abs() < 1e-12 && (d.y - 1.0).abs() < 1e-12);
    }

    fn v(x: f64, y: f64) -> DVec2 {
        DVec2::new(x, y)
    }

    #[test]
    fn snap_prefers_endpoints_then_grid() {
        let f = floor();
        let cfg = SnapConfig::default();
        // Near the corner (0,0): snaps exactly to it.
        assert_eq!(snap(v(0.03, -0.02), &f, cfg, 0.1, None), v(0.0, 0.0));
        // Far from any end point: snaps to the 0.1 m grid.
        let s = snap(v(2.04, 3.97), &f, cfg, 0.01, None);
        assert!((s.x - 2.0).abs() < 1e-9 && (s.y - 4.0).abs() < 1e-9);
        // No snapping: untouched (free angles).
        let free = SnapConfig {
            grid: false,
            endpoints: false,
            ..cfg
        };
        assert_eq!(snap(v(2.04, 3.97), &f, free, 0.1, None), v(2.04, 3.97));
    }

    #[test]
    fn hit_test_priorities() {
        let f = floor();
        let o = &f.openings[0];
        let c = opening_center(&f, o.id).expect("centre");
        assert_eq!(hit_test(&f, c, 0.05), Some(Hit::Opening(o.id)));
        let w = &f.walls[0];
        assert_eq!(hit_test(&f, w.a, 0.05), Some(Hit::WallEnd(w.id, End::A)));
        assert_eq!(hit_test(&f, v(500.0, 500.0), 0.05), None);
    }

    #[test]
    fn hit_test_wall_body_with_tolerance() {
        let f = floor();
        // Bottom wall runs (0,0)-(10,0): a point 3 cm above its middle hits it, 30 cm does not.
        assert!(matches!(
            hit_test(&f, v(5.0, 0.03), 0.05),
            Some(Hit::Wall(_))
        ));
        assert_eq!(hit_test(&f, v(5.0, 0.3), 0.05), None);
    }

    #[test]
    fn opening_is_centred_and_clamped_on_the_wall() {
        let f = floor();
        let w = &f.walls[0]; // (0,0)-(10,0)
        let (id, off) = opening_placement(&f, v(5.0, 0.02), 0.9, 0.1).expect("placement");
        assert_eq!(id, w.id);
        assert!((off - 4.55).abs() < 1e-9, "offset {off}");
        // Near the wall start the opening is pushed inside the wall.
        let (_, off) = opening_placement(&f, v(0.1, 0.0), 0.9, 0.1).expect("placement");
        assert_eq!(off, 0.0);
        // Too far from every wall.
        assert!(opening_placement(&f, v(2.0, 2.0), 0.9, 0.1).is_none());
    }

    #[test]
    fn opening_is_skipped_on_walls_shorter_than_itself() {
        let mut prj = apartment_2br();
        let fl = prj.floors[0].id;
        prj.add_wall(
            fl,
            v(20.0, 20.0),
            v(20.5, 20.0),
            wavemap_core::Material::Brick,
            12.0,
        )
        .expect("wall");
        assert!(opening_placement(&prj.floors[0], v(20.25, 20.0), 0.9, 0.1).is_none());
    }

    #[test]
    fn wall_tool_chains_and_ignores_tiny_segments() {
        let mut st = ToolState::default();
        st.set_tool(Tool::Wall);
        assert_eq!(st.wall_click(v(0.0, 0.0)), None);
        assert_eq!(st.wall_click(v(0.0, 0.01)), None, "accidental double click");
        assert_eq!(st.wall_click(v(3.0, 0.0)), Some((v(0.0, 0.0), v(3.0, 0.0))));
        assert_eq!(st.wall_start, Some(v(3.0, 0.0)), "chain continues");
        st.cancel();
        assert_eq!(st.wall_start, None);
    }
}
