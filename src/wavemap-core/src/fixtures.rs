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
