//! Validation cases of the test matrix (T01-T08, T13, E10).

use glam::DVec2;
use wavemap_core::fixtures::{add_rect_walls, apartment_2br};
use wavemap_core::validation::has_errors;
use wavemap_core::{
    FloorId, Issue, IssueKind, Material, OpeningKind, Project, RouterSpec, Severity,
    validate_floor, validate_project,
};

fn p(x: f64, y: f64) -> DVec2 {
    DVec2::new(x, y)
}

/// Project with one floor, a 6 m x 4 m brick room and a router in the middle.
fn room_with_router() -> (Project, FloorId) {
    let mut prj = Project::new("t");
    let f = prj
        .add_floor("G", 0.0, Material::ReinforcedConcrete)
        .unwrap();
    add_rect_walls(&mut prj, f, (0.0, 0.0), (6.0, 4.0), Material::Brick);
    prj.add_router(f, "R", p(3.0, 2.0), 2.0, 0.0, RouterSpec::generic())
        .unwrap();
    (prj, f)
}

fn kinds(issues: &[Issue]) -> Vec<IssueKind> {
    issues.iter().map(|i| i.kind).collect()
}

fn find(issues: &[Issue], kind: IssueKind) -> &Issue {
    issues
        .iter()
        .find(|i| i.kind == kind)
        .unwrap_or_else(|| panic!("{kind:?} not in {issues:?}"))
}

/// T08: the reference plan has no errors and no warnings.
#[test]
fn t08_reference_plan_is_valid() {
    let prj = apartment_2br();
    assert_eq!(validate_project(&prj), Vec::<Issue>::new());
}

#[test]
fn simple_room_is_valid() {
    let (prj, _) = room_with_router();
    assert!(validate_project(&prj).is_empty());
}

/// T01: zero-length wall is an error with a position.
#[test]
fn t01_zero_length_wall() {
    let (mut prj, f) = room_with_router();
    let id = prj
        .add_wall(f, p(2.0, 2.0), p(2.0, 2.0), Material::Drywall, 10.0)
        .unwrap();
    let issues = validate_floor(&prj, f);
    let i = find(&issues, IssueKind::WallZeroLength);
    assert_eq!(i.severity, Severity::Error);
    assert_eq!(i.position, Some(p(2.0, 2.0)));
    assert_eq!(
        i.subjects,
        vec![wavemap_core::validation::Subject::Wall(id)]
    );
    assert!(has_errors(&issues));
}

/// T02 / EC-01: a wall end touching nothing is a warning with position; no room is detected.
#[test]
fn t02_free_end_warns_and_room_is_not_detected() {
    let mut prj = Project::new("t");
    let f = prj.add_floor("G", 0.0, Material::Wood).unwrap();
    // Left wall stops 0.5 m short of the corner (0,0).
    for (a, b) in [
        (p(0.0, 0.0), p(6.0, 0.0)),
        (p(6.0, 0.0), p(6.0, 4.0)),
        (p(6.0, 4.0), p(0.0, 4.0)),
        (p(0.0, 4.0), p(0.0, 0.5)),
    ] {
        prj.add_wall(f, a, b, Material::Brick, 12.0).unwrap();
    }
    prj.add_room(f, "Room", p(3.0, 2.0)).unwrap();
    let issues = validate_floor(&prj, f);
    let free: Vec<_> = issues
        .iter()
        .filter(|i| i.kind == IssueKind::WallFreeEnd)
        .collect();
    assert_eq!(free.len(), 2);
    assert!(free.iter().all(|i| i.severity == Severity::Warning));
    assert!(free.iter().any(|i| i.position == Some(p(0.0, 0.5))));
    assert_eq!(
        find(&issues, IssueKind::RoomNotEnclosed).position,
        Some(p(3.0, 2.0))
    );
    assert!(!has_errors(&issues));
}

/// T03: a closed loop of collinear walls, and a hair-thin loop, are degenerate rooms (errors).
#[test]
fn t03_degenerate_room_is_an_error() {
    let mut prj = Project::new("t");
    let f = prj.add_floor("G", 0.0, Material::Wood).unwrap();
    for (a, b) in [
        (p(0.0, 0.0), p(4.0, 0.0)),
        (p(4.0, 0.0), p(2.0, 0.0)),
        (p(2.0, 0.0), p(0.0, 0.0)),
    ] {
        prj.add_wall(f, a, b, Material::Drywall, 10.0).unwrap();
    }
    let issues = validate_floor(&prj, f);
    let i = find(&issues, IssueKind::RoomDegenerate);
    assert_eq!(i.severity, Severity::Error);
    assert_eq!(i.position, Some(p(2.0, 0.0)));

    let mut thin = Project::new("t");
    let g = thin.add_floor("G", 0.0, Material::Wood).unwrap();
    add_rect_walls(&mut thin, g, (0.0, 0.0), (5.0, 0.03), Material::Drywall); // 0.15 m2
    assert!(kinds(&validate_floor(&thin, g)).contains(&IssueKind::RoomDegenerate));
}

/// T04 / EC-02: router outside the wall bounding box is a blocking error naming the router.
#[test]
fn t04_router_outside_footprint() {
    let (mut prj, f) = room_with_router();
    let id = prj
        .add_router(f, "Out", p(20.0, 2.0), 2.0, 0.0, RouterSpec::generic())
        .unwrap();
    let issues = validate_project(&prj);
    let i = find(&issues, IssueKind::RouterOutsideFootprint);
    assert_eq!(i.severity, Severity::Error);
    assert_eq!(
        i.subjects,
        vec![wavemap_core::validation::Subject::Router(id)]
    );
    assert_eq!(i.position, Some(p(20.0, 2.0)));
}

/// T05 / EC-02: router closer to the centre line than half the thickness is inside the wall.
#[test]
fn t05_router_inside_wall() {
    let (mut prj, f) = room_with_router(); // bottom wall: brick, 12 cm -> half = 6 cm
    prj.add_router(f, "In", p(3.0, 0.05), 2.0, 0.0, RouterSpec::generic())
        .unwrap();
    prj.add_router(f, "Near", p(3.0, 0.07), 2.0, 0.0, RouterSpec::generic())
        .unwrap();
    let issues = validate_project(&prj);
    let inside: Vec<_> = issues
        .iter()
        .filter(|i| i.kind == IssueKind::RouterInsideWall)
        .collect();
    assert_eq!(inside.len(), 1);
    assert_eq!(inside[0].severity, Severity::Error);
    assert_eq!(inside[0].position, Some(p(3.0, 0.05)));
}

#[test]
fn router_in_bounding_box_but_outside_every_room_warns() {
    let mut prj = apartment_2br();
    let f = prj.floors[0].id;
    // Add a free-standing L-shaped corner of walls so the bbox stays the same; use a gap:
    // remove the apartment router and put one in an unenclosed pocket by extending the bbox.
    prj.routers.clear();
    prj.add_wall(f, p(12.0, 0.0), p(12.0, 2.0), Material::Brick, 12.0)
        .unwrap();
    prj.add_router(f, "Pocket", p(11.0, 1.0), 2.0, 0.0, RouterSpec::generic())
        .unwrap();
    let issues = validate_floor(&prj, f);
    let i = find(&issues, IssueKind::RouterNotInRoom);
    assert_eq!(i.severity, Severity::Warning);
}

/// T06 / EC-09: identical walls overlap: warning naming both walls.
#[test]
fn t06_duplicate_walls_warn() {
    let (mut prj, f) = room_with_router();
    prj.add_wall(f, p(0.0, 0.0), p(6.0, 0.0), Material::Brick, 12.0)
        .unwrap();
    let issues = validate_floor(&prj, f);
    let i = find(&issues, IssueKind::WallOverlap);
    assert_eq!(i.severity, Severity::Warning);
    assert_eq!(i.subjects.len(), 2);
    assert_eq!(i.position, Some(p(3.0, 0.0)));
    assert!(!has_errors(&issues));
}

/// T07 / EC-10: 2 m door on a 1 m wall is an error; a door that fits is accepted.
#[test]
fn t07_opening_wider_than_wall() {
    let mut prj = Project::new("t");
    let f = prj.add_floor("G", 0.0, Material::Wood).unwrap();
    let w = prj
        .add_wall(f, p(0.0, 0.0), p(1.0, 0.0), Material::Drywall, 10.0)
        .unwrap();
    prj.add_opening(
        f,
        w,
        OpeningKind::Door,
        0.0,
        2.0,
        Material::Wood,
        4.0,
        false,
    )
    .unwrap();
    let issues = validate_floor(&prj, f);
    let i = find(&issues, IssueKind::OpeningExceedsWall);
    assert_eq!(i.severity, Severity::Error);

    let mut ok = Project::new("t");
    let g = ok.add_floor("G", 0.0, Material::Wood).unwrap();
    let w = ok
        .add_wall(g, p(0.0, 0.0), p(1.0, 0.0), Material::Drywall, 10.0)
        .unwrap();
    ok.add_opening(
        g,
        w,
        OpeningKind::Door,
        0.1,
        0.9,
        Material::Wood,
        4.0,
        false,
    )
    .unwrap();
    assert!(!kinds(&validate_floor(&ok, g)).contains(&IssueKind::OpeningExceedsWall));
}

#[test]
fn project_without_routers_is_blocked() {
    let mut prj = apartment_2br();
    prj.routers.clear();
    let issues = validate_project(&prj);
    assert_eq!(
        find(&issues, IssueKind::NoRouters).severity,
        Severity::Error
    );
}

/// T13: invalid tables and settings loaded from outside the builders are reported.
#[test]
fn t13_invalid_parameters_are_reported_by_project_validation() {
    let mut prj = apartment_2br();
    prj.settings.grid_m = 0.01;
    prj.settings.sensitivity_dbm = f64::NAN;
    let issues = validate_project(&prj);
    let n = issues
        .iter()
        .filter(|i| i.kind == IssueKind::InvalidParameter)
        .count();
    assert_eq!(
        n, 1,
        "settings reported once, with the first offending field"
    );
    assert!(has_errors(&issues));
}

/// E10: invalid thickness is rejected by the builder, and flagged if it arrives otherwise.
#[test]
fn e10_invalid_thickness() {
    let (mut prj, f) = room_with_router();
    assert!(
        prj.add_wall(f, p(1.0, 1.0), p(2.0, 1.0), Material::Brick, 0.0)
            .is_err()
    );
    assert!(
        prj.add_wall(f, p(1.0, 1.0), p(2.0, 1.0), Material::Brick, -3.0)
            .is_err()
    );
    // A hand-edited project could still contain one: validation catches it.
    prj.floors[0].walls[0].thickness_cm = 0.0;
    let issues = validate_floor(&prj, f);
    assert_eq!(
        find(&issues, IssueKind::WallInvalidThickness).severity,
        Severity::Error
    );
}

#[test]
fn issue_kinds_have_distinct_i18n_keys() {
    use IssueKind::*;
    let all = [
        WallZeroLength,
        WallInvalidThickness,
        WallFreeEnd,
        WallOverlap,
        OpeningExceedsWall,
        OpeningInvalid,
        RoomDegenerate,
        RoomNotEnclosed,
        RouterOutsideFootprint,
        RouterInsideWall,
        RouterNotInRoom,
        NoRouters,
        InvalidParameter,
    ];
    let mut keys: Vec<_> = all.iter().map(|k| k.i18n_key()).collect();
    keys.sort_unstable();
    keys.dedup();
    assert_eq!(keys.len(), all.len());
}

#[test]
fn validate_floor_of_unknown_floor_is_empty() {
    let prj = apartment_2br();
    assert!(validate_floor(&prj, FloorId(9999)).is_empty());
}
