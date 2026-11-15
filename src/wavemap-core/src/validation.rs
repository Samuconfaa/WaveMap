//! Plan validation: [`validate_floor`] and [`validate_project`] return a list of [`Issue`]s.
//!
//! Errors block simulation; warnings are shown to the user but do not. Every issue carries a
//! position (when meaningful) and an i18n key; the UI composes the final message.
//! The output order is deterministic (floors, then walls, openings, rooms, routers).

use glam::DVec2;

use crate::geometry::{SegmentIntersection, TOL_M, point_segment_distance, segment_intersection};
use crate::model::{FloorId, OpeningId, Project, RoomId, RouterId, WallId};
use crate::rooms::{build_wall_graph, degenerate_cycles, detect_rooms, room_at};

/// Rooms smaller than this are reported as degenerate ("dimension zero" in practice).
pub const MIN_ROOM_AREA_M2: f64 = 0.25;

/// Issue severity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    /// Blocks the simulation.
    Error,
    /// Shown to the user; the simulation can run.
    Warning,
}

/// What is wrong.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IssueKind {
    /// Wall end points coincide (T01).
    WallZeroLength,
    /// Wall thickness is not a positive finite number (E10).
    WallInvalidThickness,
    /// A wall end touches no other wall (T02, EC-01).
    WallFreeEnd,
    /// Two walls overlap along a stretch; merging is suggested (T06, EC-09).
    WallOverlap,
    /// Opening extends beyond the end of its wall (T07, EC-10).
    OpeningExceedsWall,
    /// Opening has invalid numbers or references a missing wall.
    OpeningInvalid,
    /// Closed wall loop enclosing (almost) no area (T03).
    RoomDegenerate,
    /// A named room's seed point is not inside any closed wall loop.
    RoomNotEnclosed,
    /// Router lies outside the bounding box of the walls (T04, EC-02).
    RouterOutsideFootprint,
    /// Router lies inside a wall (T05, EC-02).
    RouterInsideWall,
    /// Router is inside the bounding box but in no closed room.
    RouterNotInRoom,
    /// The project has no router: nothing to simulate.
    NoRouters,
    /// A numeric parameter (setting, table entry, router spec, coordinate) is invalid (T13).
    InvalidParameter,
}

impl IssueKind {
    /// Severity of this kind of issue.
    pub const fn severity(self) -> Severity {
        match self {
            IssueKind::WallFreeEnd
            | IssueKind::WallOverlap
            | IssueKind::RoomNotEnclosed
            | IssueKind::RouterNotInRoom => Severity::Warning,
            _ => Severity::Error,
        }
    }

    /// i18n key of the message.
    pub const fn i18n_key(self) -> &'static str {
        match self {
            IssueKind::WallZeroLength => "validation.wall_zero_length",
            IssueKind::WallInvalidThickness => "validation.wall_invalid_thickness",
            IssueKind::WallFreeEnd => "validation.wall_free_end",
            IssueKind::WallOverlap => "validation.wall_overlap",
            IssueKind::OpeningExceedsWall => "validation.opening_exceeds_wall",
            IssueKind::OpeningInvalid => "validation.opening_invalid",
            IssueKind::RoomDegenerate => "validation.room_degenerate",
            IssueKind::RoomNotEnclosed => "validation.room_not_enclosed",
            IssueKind::RouterOutsideFootprint => "validation.router_outside_footprint",
            IssueKind::RouterInsideWall => "validation.router_inside_wall",
            IssueKind::RouterNotInRoom => "validation.router_not_in_room",
            IssueKind::NoRouters => "validation.no_routers",
            IssueKind::InvalidParameter => "validation.invalid_parameter",
        }
    }
}

/// The entity an issue refers to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Subject {
    /// A wall.
    Wall(WallId),
    /// An opening.
    Opening(OpeningId),
    /// A named room.
    Room(RoomId),
    /// A router.
    Router(RouterId),
}

/// One validation finding.
#[derive(Debug, Clone, PartialEq)]
pub struct Issue {
    /// Error or warning.
    pub severity: Severity,
    /// What is wrong.
    pub kind: IssueKind,
    /// Floor the issue belongs to, if any.
    pub floor: Option<FloorId>,
    /// Where on the floor plan (metres), if meaningful.
    pub position: Option<DVec2>,
    /// Entities involved (e.g. both walls of an overlap).
    pub subjects: Vec<Subject>,
    /// Extra technical detail (parameter name and value), not localised.
    pub detail: Option<String>,
}

impl Issue {
    fn new(kind: IssueKind, floor: Option<FloorId>, position: Option<DVec2>) -> Self {
        Self {
            severity: kind.severity(),
            kind,
            floor,
            position,
            subjects: Vec::new(),
            detail: None,
        }
    }

    fn with(mut self, subjects: &[Subject]) -> Self {
        self.subjects = subjects.to_vec();
        self
    }

    fn detail(mut self, d: impl Into<String>) -> Self {
        self.detail = Some(d.into());
        self
    }
}

/// `true` if any issue is an error (the simulation must not start).
pub fn has_errors(issues: &[Issue]) -> bool {
    issues.iter().any(|i| i.severity == Severity::Error)
}

/// Validates a whole project: parameters, every floor, and the presence of a router.
pub fn validate_project(project: &Project) -> Vec<Issue> {
    let mut out = Vec::new();
    let mut param = |r: Result<(), crate::error::ValidationError>, what: &str| {
        if let Err(e) = r {
            out.push(
                Issue::new(IssueKind::InvalidParameter, None, None).detail(format!("{what}: {e}")),
            );
        }
    };
    param(project.settings.validate(), "settings");
    param(project.attenuation.validate(), "attenuation table");
    param(project.reflection.validate(), "reflection table");
    param(project.slab.validate(), "slab table");
    for floor in &project.floors {
        out.extend(validate_floor(project, floor.id));
    }
    if project.routers.is_empty() {
        out.push(Issue::new(IssueKind::NoRouters, None, None));
    }
    out
}

/// Validates one floor: walls, openings, rooms and the routers standing on it.
/// Returns an empty list if the floor does not exist.
pub fn validate_floor(project: &Project, floor_id: FloorId) -> Vec<Issue> {
    let Some(floor) = project.floor(floor_id) else {
        return Vec::new();
    };
    let fid = Some(floor_id);
    let mut out = Vec::new();

    // Walls whose coordinates are not finite cannot take part in any geometric check.
    let mut sane = Vec::new();
    for w in &floor.walls {
        if !(w.a.is_finite() && w.b.is_finite()) {
            out.push(
                Issue::new(IssueKind::InvalidParameter, fid, None)
                    .with(&[Subject::Wall(w.id)])
                    .detail("wall coordinates must be finite"),
            );
            continue;
        }
        if !(w.thickness_cm.is_finite() && w.thickness_cm > 0.0) {
            out.push(
                Issue::new(IssueKind::WallInvalidThickness, fid, Some(w.a))
                    .with(&[Subject::Wall(w.id)])
                    .detail(format!("thickness_cm = {}", w.thickness_cm)),
            );
        }
        if w.length_m() <= TOL_M {
            out.push(
                Issue::new(IssueKind::WallZeroLength, fid, Some(w.a)).with(&[Subject::Wall(w.id)]),
            );
        }
        sane.push(w.clone());
    }

    // Overlapping / duplicate walls.
    for (i, w1) in sane.iter().enumerate() {
        for w2 in &sane[i + 1..] {
            if w1.length_m() <= TOL_M || w2.length_m() <= TOL_M {
                continue;
            }
            if let SegmentIntersection::Overlap(p, q) = segment_intersection(w1.a, w1.b, w2.a, w2.b)
                && p.distance(q) > TOL_M
            {
                out.push(
                    Issue::new(IssueKind::WallOverlap, fid, Some((p + q) * 0.5))
                        .with(&[Subject::Wall(w1.id), Subject::Wall(w2.id)]),
                );
            }
        }
    }

    // Free ends.
    for p in build_wall_graph(&sane).free_ends() {
        out.push(Issue::new(IssueKind::WallFreeEnd, fid, Some(p)));
    }

    // Openings.
    for o in &floor.openings {
        let Some(wall) = sane.iter().find(|w| w.id == o.wall) else {
            out.push(
                Issue::new(IssueKind::OpeningInvalid, fid, None)
                    .with(&[Subject::Opening(o.id)])
                    .detail("host wall not found"),
            );
            continue;
        };
        let numbers_ok = o.offset_m.is_finite()
            && o.offset_m >= 0.0
            && o.width_m.is_finite()
            && o.width_m > 0.0
            && o.thickness_cm.is_finite()
            && o.thickness_cm > 0.0;
        let len = wall.length_m();
        let start = if len > 0.0 && o.offset_m.is_finite() {
            wall.a + (wall.b - wall.a) * (o.offset_m / len)
        } else {
            wall.a
        };
        if !numbers_ok {
            out.push(
                Issue::new(IssueKind::OpeningInvalid, fid, Some(wall.a))
                    .with(&[Subject::Opening(o.id)])
                    .detail(format!(
                        "offset_m = {}, width_m = {}, thickness_cm = {}",
                        o.offset_m, o.width_m, o.thickness_cm
                    )),
            );
        } else if o.offset_m + o.width_m > len + TOL_M {
            out.push(
                Issue::new(IssueKind::OpeningExceedsWall, fid, Some(start))
                    .with(&[Subject::Opening(o.id), Subject::Wall(wall.id)])
                    .detail(format!(
                        "opening ends at {} m, wall is {len} m long",
                        o.offset_m + o.width_m
                    )),
            );
        }
    }

    // Rooms.
    let rooms = detect_rooms(&sane);
    for r in &rooms {
        if r.area_m2 < MIN_ROOM_AREA_M2 {
            let c: DVec2 = r.polygon.iter().sum::<DVec2>() / r.polygon.len() as f64;
            out.push(
                Issue::new(IssueKind::RoomDegenerate, fid, Some(c))
                    .detail(format!("area = {:.3} m2", r.area_m2)),
            );
        }
    }
    for c in degenerate_cycles(&sane) {
        out.push(Issue::new(IssueKind::RoomDegenerate, fid, Some(c)).detail("area = 0 m2"));
    }
    for room in &floor.rooms {
        if room_at(&rooms, room.seed).is_none() {
            out.push(
                Issue::new(IssueKind::RoomNotEnclosed, fid, Some(room.seed))
                    .with(&[Subject::Room(room.id)]),
            );
        }
    }

    // Routers on this floor.
    let footprint = sane.iter().fold(None, |acc: Option<(DVec2, DVec2)>, w| {
        let (lo, hi) = (w.a.min(w.b), w.a.max(w.b));
        Some(acc.map_or((lo, hi), |(l, h)| (l.min(lo), h.max(hi))))
    });
    for r in project.routers.iter().filter(|r| r.floor == floor_id) {
        if let Err(e) = r.validate() {
            out.push(
                Issue::new(IssueKind::InvalidParameter, fid, Some(r.position))
                    .with(&[Subject::Router(r.id)])
                    .detail(e.to_string()),
            );
            continue;
        }
        let Some((lo, hi)) = footprint else { continue };
        let p = r.position;
        let subject = [Subject::Router(r.id)];
        if p.x < lo.x - TOL_M || p.x > hi.x + TOL_M || p.y < lo.y - TOL_M || p.y > hi.y + TOL_M {
            out.push(Issue::new(IssueKind::RouterOutsideFootprint, fid, Some(p)).with(&subject));
        } else if sane
            .iter()
            .any(|w| point_segment_distance(p, w.a, w.b) < w.thickness_cm / 200.0)
        {
            out.push(Issue::new(IssueKind::RouterInsideWall, fid, Some(p)).with(&subject));
        } else if room_at(&rooms, p).is_none() {
            out.push(Issue::new(IssueKind::RouterNotInRoom, fid, Some(p)).with(&subject));
        }
    }
    out
}
