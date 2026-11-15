//! Tests of the reflection model (T18, T19, T22) and of the corridor case.
//! Expected values are computed by hand from the formulas in `docs/architecture.md`.

use glam::DVec2;
use wavemap_core::model::{FloorId, Project, RouterSpec};
use wavemap_core::{Band, Material};
use wavemap_sim::combine::{dbm_to_mw, mw_to_dbm, sum_dbm};
use wavemap_sim::pathloss::fspl_1m_db;
use wavemap_sim::reflections::{ImageSet, Path, PathKind};
use wavemap_sim::{PropagationModel, RayTracing2D, Scene, SimRequest};

const MODEL: RayTracing2D = RayTracing2D;
/// Brick reflection loss in the default table (dB).
const BRICK_REFLECTION_DB: f64 = 8.0;

fn v(x: f64, y: f64) -> DVec2 {
    DVec2::new(x, y)
}

/// A router at `(0, 2)` and long brick walls at the given `y` values (a corridor with two).
fn corridor(wall_ys: &[f64]) -> (Project, FloorId) {
    let mut prj = Project::new("corridor");
    let f = prj
        .add_floor("f", 0.0, Material::ReinforcedConcrete)
        .expect("floor");
    prj.add_router(f, "r", v(0.0, 2.0), 1.0, 0.0, RouterSpec::generic())
        .expect("router");
    for &y in wall_ys {
        prj.add_wall(f, v(-40.0, y), v(40.0, y), Material::Brick, 12.0)
            .expect("wall");
    }
    (prj, f)
}

fn paths(prj: &Project, f: FloorId, order: u8, rx: DVec2) -> Vec<Path> {
    let scene = Scene::compile(prj.floor(f).expect("floor"));
    let set = ImageSet::build(&scene, prj.routers[0].position, order);
    let mut out = Vec::new();
    set.paths_to(&scene, rx, |_| BRICK_REFLECTION_DB, &mut out);
    out
}

fn power(prj: &Project, f: FloorId, order: u8, rx: DVec2) -> f64 {
    let mut prj = prj.clone();
    prj.settings.max_reflection_order = order;
    // Reflections only: the free ends of the walls would add diffracted rays.
    prj.settings.max_diffraction_order = 0;
    let scene = Scene::compile(prj.floor(f).expect("floor"));
    let req = SimRequest::from_project(&prj, f, Band::Ghz2_4).expect("request");
    MODEL.received_power_dbm(&scene, &req, 0, rx)
}

/// Power of one ray of total length `d` (m) that lost `loss_db` on top of free space.
fn ray(d: f64, loss_db: f64) -> f64 {
    23.0 - fspl_1m_db(Band::Ghz2_4.default_frequency_ghz()) - 20.0 * d.log10() - loss_db
}

#[test]
fn t18_mirror_image_gives_the_reflection_point() {
    let (prj, f) = corridor(&[0.0]);
    let p = paths(&prj, f, 1, v(6.0, 2.0));
    assert_eq!(p.len(), 1);
    let pts = p[0].points();
    assert_eq!(pts.len(), 3);
    assert!(pts[1].distance(v(3.0, 0.0)) < 1e-9, "{:?}", pts[1]);
    // Length equals the distance receiver - image, sqrt(6^2 + 4^2).
    assert!((p[0].length_m() - 52f64.sqrt()).abs() < 1e-9);
    assert_eq!(p[0].kind, PathKind::Reflection(1));
}

#[test]
fn reflection_outside_the_segment_is_discarded() {
    let mut prj = Project::new("short wall");
    let f = prj
        .add_floor("f", 0.0, Material::ReinforcedConcrete)
        .expect("floor");
    prj.add_router(f, "r", v(0.0, 2.0), 1.0, 0.0, RouterSpec::generic())
        .expect("router");
    // The reflection point would be at x = 3, but the wall ends at x = 2.
    prj.add_wall(f, v(-5.0, 0.0), v(2.0, 0.0), Material::Brick, 12.0)
        .expect("wall");
    assert!(paths(&prj, f, 1, v(6.0, 2.0)).is_empty());
    assert_eq!(paths(&prj, f, 1, v(1.0, 2.0)).len(), 1);
}

#[test]
fn receiver_behind_the_wall_gets_no_reflection() {
    let (prj, f) = corridor(&[0.0]);
    assert!(paths(&prj, f, 2, v(6.0, -2.0)).is_empty());
}

#[test]
fn t19_two_parallel_walls_give_order_1_and_2_but_no_order_3() {
    let (prj, f) = corridor(&[0.0, 4.0]);
    let rx = v(10.0, 2.0);
    let count = |order: u8, kind: u8| {
        paths(&prj, f, order, rx)
            .iter()
            .filter(|p| p.kind == PathKind::Reflection(kind))
            .count()
    };
    assert_eq!(paths(&prj, f, 0, rx).len(), 0);
    assert_eq!((count(1, 1), count(1, 2)), (2, 0));
    assert_eq!((count(2, 1), count(2, 2)), (2, 2));
    assert_eq!(paths(&prj, f, 2, rx).len(), 4);
    // Order 2 paths bounce twice: images at (0, 10) and (0, -6).
    let mut lens: Vec<f64> = paths(&prj, f, 2, rx)
        .iter()
        .filter(|p| p.kind == PathKind::Reflection(2))
        .map(Path::length_m)
        .collect();
    lens.sort_by(f64::total_cmp);
    assert!(
        (lens[0] - (100.0f64 + 64.0).sqrt()).abs() < 1e-9,
        "{lens:?}"
    );
    assert!(
        (lens[1] - (100.0f64 + 64.0).sqrt()).abs() < 1e-9,
        "{lens:?}"
    );
    // No path ever has more than two reflections (three inner points is order 3).
    assert!(paths(&prj, f, 2, rx).iter().all(|p| p.points().len() <= 4));
}

#[test]
fn t22_two_equal_rays_add_three_db() {
    assert!((sum_dbm(&[-50.0, -50.0]) - (-50.0 + 10.0 * 2f64.log10())).abs() < 1e-9);
    // In the model: the router sits midway between two identical walls, so the two order-1
    // rays have the same length and the same loss.
    let (prj, f) = corridor(&[0.0, 4.0]);
    let rx = v(6.0, 2.0);
    let direct = power(&prj, f, 0, rx);
    assert!((direct - ray(6.0, 0.0)).abs() < 1e-9);
    let d1 = 52f64.sqrt();
    let refl = ray(d1, BRICK_REFLECTION_DB);
    let expected = mw_to_dbm(dbm_to_mw(direct) + 2.0 * dbm_to_mw(refl));
    let got = power(&prj, f, 1, rx);
    assert!((got - expected).abs() < 1e-9, "{got} vs {expected}");
    // The two reflected rays alone differ from one of them by 3.01 dB.
    assert!((sum_dbm(&[refl, refl]) - refl - 3.0103).abs() < 1e-3);
}

#[test]
fn order_zero_is_the_direct_path_only() {
    let (prj, f) = corridor(&[0.0, 4.0]);
    for x in [3.0, 6.0, 12.0] {
        let p = power(&prj, f, 0, v(x, 2.0));
        assert!((p - ray(x, 0.0)).abs() < 1e-9);
    }
}

#[test]
fn corridor_power_grows_with_reflection_order() {
    let (prj, f) = corridor(&[0.0, 4.0]);
    let rx = v(15.0, 2.0);
    let (p0, p1, p2) = (
        power(&prj, f, 0, rx),
        power(&prj, f, 1, rx),
        power(&prj, f, 2, rx),
    );
    assert!(p1 > p0 + 0.1, "{p0} {p1}");
    assert!(p2 > p1 + 0.01, "{p1} {p2}");
    // Reflections never remove power: at most the sum of all rays above the direct one.
    assert!(p2 < p0 + 10.0);
}

#[test]
fn reflected_legs_pay_transmission_loss_of_walls_they_cross() {
    let (mut prj, f) = corridor(&[0.0]);
    // Drywall partition across the way, between the router and the reflection point.
    prj.add_wall(f, v(1.5, 0.5), v(1.5, 3.5), Material::Drywall, 10.0)
        .expect("partition");
    let rx = v(6.0, 2.0);
    let direct = ray(6.0, 3.0); // normal incidence, 0.3 dB/cm x 10 cm
    // First leg (0,2) -> (3,0) crosses x = 1.5 with cos = 3 / sqrt(13).
    let cos = 3.0 / 13f64.sqrt();
    let refl = ray(52f64.sqrt(), BRICK_REFLECTION_DB + 3.0 / cos);
    let expected = mw_to_dbm(dbm_to_mw(direct) + dbm_to_mw(refl));
    let got = power(&prj, f, 1, rx);
    assert!((got - expected).abs() < 1e-9, "{got} vs {expected}");
}

/// Timing probe for it-09 (`cargo test --release -p wavemap-sim -- --ignored --nocapture`).
#[test]
#[ignore = "timing probe, run by hand"]
fn timing_apartment_by_reflection_order() {
    use std::time::Instant;
    use wavemap_core::fixtures::apartment_2br;
    use wavemap_sim::JobControl;
    for order in 0..=2u8 {
        let mut prj = apartment_2br();
        prj.settings.max_reflection_order = order;
        prj.settings.max_diffraction_order = 0;
        let f = prj.floors[0].id;
        let scene = Scene::compile(prj.floor(f).expect("floor"));
        let req = SimRequest::from_project(&prj, f, Band::Ghz2_4).expect("request");
        let t = Instant::now();
        let res = MODEL
            .simulate_floor(&scene, &req, &JobControl::new())
            .expect("result");
        let cells = res.cols * res.rows;
        let us = t.elapsed().as_secs_f64() * 1e6 / cells as f64;
        println!(
            "R={order}: {cells} cells, {:?}, {us:.1} us/cell, {} segments",
            t.elapsed(),
            scene.segments().len()
        );
    }
}
