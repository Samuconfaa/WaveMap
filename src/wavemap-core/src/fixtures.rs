//! Reusable reference plans for tests of `core`, `sim` and `app`.
//!
//! Building a plan from code is the only way to create one until persistence (it-03) and the
//! editor (it-04) exist. The plans here are *valid*: `validate_project` returns no issues.

use glam::DVec2;

use crate::materials::Material;
use crate::model::{FloorId, OpeningKind, Project, RouterSpec};

fn p(x: f64, y: f64) -> DVec2 {
    DVec2::new(x, y)
}

/// Adds the four walls of an axis-aligned rectangle (counter-clockwise from the lower left).
pub fn add_rect_walls(
    prj: &mut Project,
    floor: FloorId,
    (x0, y0): (f64, f64),
    (x1, y1): (f64, f64),
    material: Material,
) {
    let t = material.default_thickness_cm();
    let corners = [p(x0, y0), p(x1, y0), p(x1, y1), p(x0, y1)];
    for i in 0..4 {
        // The coordinates are finite constants and the thickness is a default, so this cannot fail.
        let _ = prj.add_wall(floor, corners[i], corners[(i + 1) % 4], material, t);
    }
}

/// Two-bedroom apartment, one floor, 10 m x 8 m: living room on the left (6 m wide), two
/// bedrooms on the right separated by a T-junction wall, two doors, one window, one router.
pub fn apartment_2br() -> Project {
    let mut prj = Project::new("apartment_2br");
    // Constants below are valid by construction: `expect` is acceptable in fixtures only.
    #[allow(clippy::expect_used)]
    {
        let f = prj
            .add_floor("Ground floor", 0.0, Material::ReinforcedConcrete)
            .expect("valid floor");
        add_rect_walls(&mut prj, f, (0.0, 0.0), (10.0, 8.0), Material::Brick);
        let t = Material::Drywall.default_thickness_cm();
        let living_wall = prj
            .add_wall(f, p(6.0, 0.0), p(6.0, 8.0), Material::Drywall, t)
            .expect("valid wall");
        prj.add_wall(f, p(6.0, 4.0), p(10.0, 4.0), Material::Drywall, t)
            .expect("valid wall");
        for offset in [1.5, 5.5] {
            prj.add_opening(
                f,
                living_wall,
                OpeningKind::Door,
                offset,
                0.9,
                Material::Wood,
                4.0,
                false,
            )
            .expect("valid door");
        }
        let south = prj
            .floor(f)
            .and_then(|fl| fl.walls.first())
            .map(|w| w.id)
            .expect("south wall");
        prj.add_opening(
            f,
            south,
            OpeningKind::Window,
            3.0,
            1.5,
            Material::Glass,
            1.0,
            false,
        )
        .expect("valid window");
        prj.add_room(f, "Living room", p(3.0, 4.0))
            .expect("valid room");
        prj.add_room(f, "Bedroom 1", p(8.0, 2.0))
            .expect("valid room");
        prj.add_room(f, "Bedroom 2", p(8.0, 6.0))
            .expect("valid room");
        prj.add_router(f, "Router", p(3.0, 4.0), 2.0, 0.0, RouterSpec::generic())
            .expect("valid router");
    }
    prj
}

/// Two-floor townhouse, 8 m x 6 m per floor, 3 m between levels. Ground floor: brick shell,
/// one drywall partition with an open doorway, router in the hall. First floor: brick shell
/// and one drywall partition with a closed door. The slab below the first floor is concrete.
pub fn townhouse_2floor() -> Project {
    let mut prj = Project::new("townhouse_2floor");
    #[allow(clippy::expect_used)]
    {
        let t = Material::Drywall.default_thickness_cm();
        let ground = prj
            .add_floor("Ground floor", 0.0, Material::ReinforcedConcrete)
            .expect("valid floor");
        add_rect_walls(&mut prj, ground, (0.0, 0.0), (8.0, 6.0), Material::Brick);
        let part0 = prj
            .add_wall(ground, p(4.0, 0.0), p(4.0, 6.0), Material::Drywall, t)
            .expect("valid wall");
        prj.add_opening(
            ground,
            part0,
            OpeningKind::Door,
            2.5,
            0.9,
            Material::Wood,
            4.0,
            true,
        )
        .expect("valid door");
        prj.add_room(ground, "Kitchen", p(2.0, 3.0))
            .expect("valid room");
        prj.add_room(ground, "Living room", p(6.0, 3.0))
            .expect("valid room");

        let upper = prj
            .add_floor("First floor", 3.0, Material::ReinforcedConcrete)
            .expect("valid floor");
        add_rect_walls(&mut prj, upper, (0.0, 0.0), (8.0, 6.0), Material::Brick);
        let part1 = prj
            .add_wall(upper, p(0.0, 3.0), p(8.0, 3.0), Material::Drywall, t)
            .expect("valid wall");
        prj.add_opening(
            upper,
            part1,
            OpeningKind::Door,
            3.0,
            0.9,
            Material::Wood,
            4.0,
            false,
        )
        .expect("valid door");
        prj.add_room(upper, "Bedroom 1", p(4.0, 1.5))
            .expect("valid room");
        prj.add_room(upper, "Bedroom 2", p(4.0, 4.5))
            .expect("valid room");

        prj.add_router(
            ground,
            "Router",
            p(2.0, 3.0),
            1.5,
            0.0,
            RouterSpec::generic(),
        )
        .expect("valid router");
    }
    prj
}

/// Adds a drywall partition from `a` to `b` with a 0.9 m wooden door in its middle.
#[allow(clippy::expect_used)]
fn partition_with_door(prj: &mut Project, f: FloorId, a: DVec2, b: DVec2, open: bool) {
    let t = Material::Drywall.default_thickness_cm();
    let wall = prj
        .add_wall(f, a, b, Material::Drywall, t)
        .expect("valid wall");
    let offset = (a.distance(b) - 0.9) / 2.0;
    prj.add_opening(
        f,
        wall,
        OpeningKind::Door,
        offset,
        0.9,
        Material::Wood,
        4.0,
        open,
    )
    .expect("valid door");
}

/// Reference plan of the time budget (spec F3.4): one floor of 150 m² (15 m x 10 m), five
/// rooms behind drywall partitions with doors (two open), two windows, two routers.
pub fn reference_150m2() -> Project {
    let mut prj = Project::new("reference_150m2");
    #[allow(clippy::expect_used)]
    {
        let f = prj
            .add_floor("Ground floor", 0.0, Material::ReinforcedConcrete)
            .expect("valid floor");
        add_rect_walls(&mut prj, f, (0.0, 0.0), (15.0, 10.0), Material::Brick);
        // Partitions: two full-height ones and two half ones meeting them in T joints.
        partition_with_door(&mut prj, f, p(5.0, 0.0), p(5.0, 10.0), true);
        partition_with_door(&mut prj, f, p(10.0, 0.0), p(10.0, 10.0), false);
        partition_with_door(&mut prj, f, p(0.0, 5.0), p(5.0, 5.0), false);
        partition_with_door(&mut prj, f, p(10.0, 5.0), p(15.0, 5.0), true);
        let south = prj
            .floor(f)
            .and_then(|fl| fl.walls.first())
            .map(|w| w.id)
            .expect("south wall");
        for offset in [6.5, 11.5] {
            prj.add_opening(
                f,
                south,
                OpeningKind::Window,
                offset,
                1.5,
                Material::Glass,
                1.0,
                false,
            )
            .expect("valid window");
        }
        for (name, at) in [
            ("Room 1", p(2.5, 2.5)),
            ("Room 2", p(2.5, 7.5)),
            ("Living room", p(7.5, 5.0)),
            ("Room 3", p(12.5, 2.5)),
            ("Room 4", p(12.5, 7.5)),
        ] {
            prj.add_room(f, name, at).expect("valid room");
        }
        for (name, at) in [("Router A", p(7.5, 5.0)), ("Router B", p(12.5, 7.5))] {
            prj.add_router(f, name, at, 2.0, 0.0, RouterSpec::generic())
                .expect("valid router");
        }
    }
    prj
}

/// Stress plan (edge case E01): one 2000 m² office floor (50 m x 40 m) split into a grid of
/// 5 m x 5 m rooms. Every partition piece has a door in its middle, open on alternate pieces,
/// so the floor has hundreds of segments and diffracting wedges. Four routers.
pub fn office_2000m2() -> Project {
    let mut prj = Project::new("office_2000m2");
    #[allow(clippy::expect_used)]
    {
        let f = prj
            .add_floor("Office floor", 0.0, Material::ReinforcedConcrete)
            .expect("valid floor");
        add_rect_walls(
            &mut prj,
            f,
            (0.0, 0.0),
            (50.0, 40.0),
            Material::ReinforcedConcrete,
        );
        for k in 1..10 {
            for j in 0..8 {
                let x = 5.0 * f64::from(k);
                let (y0, y1) = (5.0 * f64::from(j), 5.0 * f64::from(j + 1));
                partition_with_door(&mut prj, f, p(x, y0), p(x, y1), (j + k) % 2 == 0);
            }
        }
        for j in 1..8 {
            for k in 0..10 {
                let y = 5.0 * f64::from(j);
                let (x0, x1) = (5.0 * f64::from(k), 5.0 * f64::from(k + 1));
                partition_with_door(&mut prj, f, p(x0, y), p(x1, y), (j + k) % 2 == 1);
            }
        }
        for (i, at) in [p(12.5, 10.0), p(37.5, 10.0), p(12.5, 30.0), p(37.5, 30.0)]
            .into_iter()
            .enumerate()
        {
            prj.add_router(
                f,
                format!("Router {}", i + 1),
                at + p(0.5, 0.5),
                2.5,
                0.0,
                RouterSpec::generic(),
            )
            .expect("valid router");
        }
    }
    prj
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::validation::validate_project;

    #[test]
    fn budget_plans_are_valid_and_have_the_declared_size() {
        for (prj, area) in [(reference_150m2(), 150.0), (office_2000m2(), 2000.0)] {
            assert!(
                validate_project(&prj).is_empty(),
                "{}: {:?}",
                prj.name,
                validate_project(&prj)
            );
            assert!(prj.check_integrity().is_ok());
            let walls = &prj.floors[0].walls;
            let (mut min, mut max) = (DVec2::splat(f64::MAX), DVec2::splat(f64::MIN));
            for w in walls {
                min = min.min(w.a).min(w.b);
                max = max.max(w.a).max(w.b);
            }
            let size = max - min;
            assert!((size.x * size.y - area).abs() < 1e-9, "{}", prj.name);
        }
        assert_eq!(reference_150m2().routers.len(), 2);
    }

    #[test]
    fn reference_plans_are_valid() {
        assert!(validate_project(&apartment_2br()).is_empty());
        let t = townhouse_2floor();
        assert!(
            validate_project(&t).is_empty(),
            "{:?}",
            validate_project(&t)
        );
        assert_eq!(t.floors.len(), 2);
        assert!(t.check_integrity().is_ok());
    }
}
