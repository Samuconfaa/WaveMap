//! Tests of the UTD diffraction model (T20, T21, T23, T27, E13, E17).
//! Expected values come from the formulas in `docs/architecture.md` and from the known UTD
//! results for a half-plane (half the incident field at the shadow boundary).

use std::sync::Arc;

use glam::DVec2;
use wavemap_core::fixtures::apartment_2br;
use wavemap_core::model::{FloorId, OpeningKind, Project, RouterSpec};
use wavemap_core::{Band, Material};
use wavemap_sim::combine::{MAX_RAYS, MIN_RAY_DBM, dbm_to_mw, mw_to_dbm};
use wavemap_sim::diffraction::{DiffractionGraph, Search, edge_loss_db, wavenumber};
use wavemap_sim::reflections::{Path, PathKind};
use wavemap_sim::scene::Wedge;
use wavemap_sim::{JobHandle, PropagationModel, RayTracing2D, Scene, SimRequest};

const MODEL: RayTracing2D = RayTracing2D;

fn v(x: f64, y: f64) -> DVec2 {
    DVec2::new(x, y)
}

fn k() -> f64 {
    wavenumber(Band::Ghz2_4.default_frequency_ghz())
}

/// One floor, a router at `router` (generic, 1 m high like the receiver) and brick walls.
fn plan(router: DVec2, walls: &[(DVec2, DVec2)]) -> (Project, FloorId) {
    let mut prj = Project::new("diffraction");
    let f = prj
        .add_floor("f", 0.0, Material::ReinforcedConcrete)
        .expect("floor");
    prj.add_router(f, "r", router, 1.0, 0.0, RouterSpec::generic())
        .expect("router");
    for &(a, b) in walls {
        prj.add_wall(f, a, b, Material::Brick, 12.0).expect("wall");
    }
    (prj, f)
}

fn power(prj: &Project, f: FloorId, reflections: u8, diffractions: u8, rx: DVec2) -> f64 {
    let mut prj = prj.clone();
    prj.settings.max_reflection_order = reflections;
    prj.settings.max_diffraction_order = diffractions;
    let scene = Scene::compile(prj.floor(f).expect("floor"));
    let req = SimRequest::from_project(&prj, f, Band::Ghz2_4).expect("request");
    MODEL.received_power_dbm(&scene, &req, 0, rx)
}

fn wedge_at(scene: &Scene, p: DVec2) -> Wedge {
    *scene
        .wedges()
        .iter()
        .find(|w| w.point.distance(p) < 1e-9)
        .expect("wedge at point")
}

/// Every geometric path up to `order` edges, without walls and without pruning.
fn all_paths(scene: &Scene, source: DVec2, rx: DVec2, order: u8) -> Vec<Path> {
    let no_walls = |_: DVec2, _: DVec2| 0.0;
    let never = |_: f64, _: f64| false;
    let search = Search {
        max_order: order,
        k: k(),
        wall_loss_db: &no_walls,
        too_weak: &never,
    };
    let mut out = Vec::new();
    DiffractionGraph::build(scene).paths_to(scene, source, rx, &search, &mut out);
    out
}

/// Half-plane: a brick wall going down from the origin; the router is up-left, so the shadow
/// boundary is the ray from the router through the origin.
fn half_plane() -> (Project, FloorId, DVec2) {
    let router = v(-4.0, 3.0);
    let (prj, f) = plan(router, &[(v(0.0, 0.0), v(0.0, -30.0))]);
    (prj, f, router)
}

/// Receiver 5 m from the edge, rotated by `deg` from the shadow boundary towards the wall
/// (positive = deeper into the shadow).
fn around_edge(deg: f64) -> DVec2 {
    let boundary = v(4.0, -3.0).normalize();
    let a = -deg.to_radians();
    v(
        boundary.x * a.cos() - boundary.y * a.sin(),
        boundary.x * a.sin() + boundary.y * a.cos(),
    ) * 5.0
}

#[test]
fn t20_half_plane_loses_six_db_at_the_shadow_boundary() {
    let (prj, f, router) = half_plane();
    let scene = Scene::compile(prj.floor(f).expect("floor"));
    let edge = wedge_at(&scene, DVec2::ZERO);
    assert!((edge.n - 2.0).abs() < 1e-12, "a free end is a half-plane");
    let loss = edge_loss_db(&edge, router, around_edge(0.0), 5.0, k()).expect("valid");
    assert!((loss - 6.02).abs() < 1.5, "{loss} dB at the boundary");
}

#[test]
fn t20_diffracted_ray_is_continuous_across_the_shadow_boundary() {
    let (prj, f, router) = half_plane();
    let scene = Scene::compile(prj.floor(f).expect("floor"));
    let edge = wedge_at(&scene, DVec2::ZERO);
    let loss = |deg: f64| edge_loss_db(&edge, router, around_edge(deg), 5.0, k()).expect("valid");
    // Either side of the boundary, and on it, the loss changes smoothly.
    for d in [1e-6, 1e-3, 0.1] {
        assert!((loss(d) - loss(-d)).abs() < 0.5, "jump at ±{d} deg");
        assert!((loss(d) - loss(0.0)).abs() < 0.5);
    }
    // Deeper into the shadow the loss grows, into the lit side it grows too (the diffracted
    // ray matters only near the boundary).
    assert!(loss(30.0) > loss(5.0) && loss(5.0) > loss(0.0));
    assert!(loss(-30.0) > loss(0.0));
}

#[test]
fn t20_behind_the_edge_power_is_below_free_space_and_above_the_wall_only_case() {
    let (prj, f, _) = half_plane();
    let rx = around_edge(40.0);
    let (open, fo) = plan(v(-4.0, 3.0), &[]);
    let free = power(&open, fo, 0, 0, rx);
    let through_wall = power(&prj, f, 0, 0, rx);
    let with_edge = power(&prj, f, 0, 1, rx);
    assert!(with_edge < free, "{with_edge} vs free {free}");
    assert!(
        with_edge > through_wall,
        "{with_edge} vs wall only {through_wall}"
    );
}

/// Two parallel walls hanging down from `y = 0`, at `x = 0` and `x = 2`. The router is left of
/// the first, the receiver right of the second: the double edge path goes over both tops.
fn two_screens() -> (Project, FloorId, DVec2, DVec2) {
    let router = v(-4.0, -3.0);
    let rx = v(6.0, -3.0);
    let (prj, f) = plan(
        router,
        &[(v(0.0, 0.0), v(0.0, -30.0)), (v(2.0, 0.0), v(2.0, -30.0))],
    );
    (prj, f, router, rx)
}

fn has_chain(paths: &[Path], chain: &[DVec2]) -> Option<Path> {
    paths
        .iter()
        .find(|p| {
            let pts = p.points();
            pts.len() == chain.len() + 2
                && pts[1..=chain.len()]
                    .iter()
                    .zip(chain)
                    .all(|(a, b)| a.distance(*b) < 1e-9)
        })
        .copied()
}

#[test]
fn t21_two_edges_in_sequence_exist_only_with_order_two() {
    let (prj, f, router, rx) = two_screens();
    let scene = Scene::compile(prj.floor(f).expect("floor"));
    let tops = [v(0.0, 0.0), v(2.0, 0.0)];
    let d1 = all_paths(&scene, router, rx, 1);
    assert!(d1.iter().all(|p| p.kind == PathKind::Diffraction(1)));
    assert!(has_chain(&d1, &tops).is_none());
    let d2 = all_paths(&scene, router, rx, 2);
    let double = has_chain(&d2, &tops).expect("path over both tops");
    assert_eq!(double.kind, PathKind::Diffraction(2));
    // The double path loses more than the single path over the first top alone.
    let single = has_chain(&d1, &tops[..1]).expect("path over the first top");
    assert!(double.extra_loss_db > single.extra_loss_db);
    // But it is still a usable ray: P = 23 dBm - FSPL(1 m) - 20 log10(length) - loss.
    let fspl_1m = wavemap_sim::pathloss::fspl_1m_db(Band::Ghz2_4.default_frequency_ghz());
    let p = 23.0 - fspl_1m - 20.0 * double.length_m().log10() - double.extra_loss_db;
    assert!(p > MIN_RAY_DBM, "{p} dBm");
}

#[test]
fn t21_second_order_adds_power_behind_two_screens() {
    let (prj, f, _, rx) = two_screens();
    let one = power(&prj, f, 0, 1, rx);
    let two = power(&prj, f, 0, 2, rx);
    assert!(two >= one, "{two} < {one}");
}

/// A comb of short free-standing walls: many wedges, many diffracted rays.
fn comb() -> (Project, FloorId) {
    let walls: Vec<_> = (0..20)
        .map(|i| {
            let x = f64::from(i) * 0.8;
            (v(x, 2.0), v(x, 3.0))
        })
        .collect();
    plan(v(-2.0, 0.0), &walls)
}

#[test]
fn t23_at_most_64_rays_and_weak_rays_are_dropped() {
    let (mut prj, f) = comb();
    prj.settings.max_reflection_order = 2;
    prj.settings.max_diffraction_order = 2;
    let scene = Scene::compile(prj.floor(f).expect("floor"));
    let req = SimRequest::from_project(&prj, f, Band::Ghz2_4).expect("request");
    let rx = v(8.0, 5.0);
    let rays = MODEL.rays_dbm(&scene, &req, 0, rx);
    assert!(rays.len() > MAX_RAYS, "only {} rays", rays.len());
    // Expected: the 64 strongest rays above -110 dBm, summed in mW.
    let mut kept: Vec<f64> = rays.iter().copied().filter(|&r| r >= MIN_RAY_DBM).collect();
    kept.sort_by(|a, b| b.total_cmp(a));
    kept.truncate(MAX_RAYS);
    let expected = mw_to_dbm(kept.iter().map(|&r| dbm_to_mw(r)).sum());
    let got = MODEL.received_power_dbm(&scene, &req, 0, rx);
    assert!((got - expected).abs() < 1e-9, "{got} vs {expected}");
    let everything = mw_to_dbm(rays.iter().map(|&r| dbm_to_mw(r)).sum());
    assert!(got < everything);
}

#[test]
fn t27_result_with_diffraction_does_not_depend_on_the_number_of_threads() {
    let mut prj = apartment_2br();
    prj.settings.grid_m = 0.2;
    prj.settings.max_diffraction_order = 2;
    let f = prj.floors[0].id;
    let scene = Arc::new(Scene::compile(prj.floor(f).expect("floor")));
    let req = Arc::new(SimRequest::from_project(&prj, f, Band::Ghz2_4).expect("request"));
    let run = |threads| {
        JobHandle::spawn(
            Arc::new(RayTracing2D),
            Arc::clone(&scene),
            Arc::clone(&req),
            Some(threads),
            false,
        )
        .wait()
        .expect("result")
        .result
    };
    let one = run(1);
    let four = run(4);
    assert_eq!(one.power_dbm.len(), four.power_dbm.len());
    assert!(
        one.power_dbm
            .iter()
            .zip(&four.power_dbm)
            .all(|(a, b)| a.to_bits() == b.to_bits()),
        "grids differ bit by bit"
    );
    assert_eq!(one.best_router, four.best_router);
}

#[test]
fn e13_open_door_does_not_attenuate_and_its_jambs_diffract() {
    let mut prj = apartment_2br();
    let f = prj.floors[0].id;
    let door = prj.floors[0]
        .openings
        .iter()
        .find(|o| o.kind == OpeningKind::Door)
        .map(|o| o.id)
        .expect("door");
    prj.floor_mut_by_id(f)
        .and_then(|fl| fl.openings.iter_mut().find(|o| o.id == door))
        .expect("opening")
        .open = true;
    let scene = Scene::compile(prj.floor(f).expect("floor"));
    // The first door is in the wall x = 6, from y = 1.5 to y = 2.4.
    let jambs = [v(6.0, 1.5), v(6.0, 2.4)];
    for j in jambs {
        let w = wedge_at(&scene, j);
        assert!((w.n - 2.0).abs() < 1e-12, "a jamb is a free end");
    }
    // A receiver beside the door, out of sight through the gap, gets more with diffraction.
    let router = prj.routers[0].id;
    prj.routers.retain(|r| r.id != router);
    prj.add_router(f, "r", v(3.0, 1.95), 1.0, 0.0, RouterSpec::generic())
        .expect("router");
    let rx = v(7.0, 5.0);
    let without = power(&prj, f, 0, 0, rx);
    let with = power(&prj, f, 0, 1, rx);
    assert!(with > without, "{with} vs {without}");
}

#[test]
fn e17_receiver_on_a_wall_or_on_an_edge_gives_finite_values() {
    let prj = apartment_2br();
    let f = prj.floors[0].id;
    // On the drywall x = 6 (middle), on its end against the outer wall, and on an outer
    // corner of the building (a wedge).
    for rx in [v(6.0, 5.0), v(6.0, 0.0), v(0.0, 0.0), v(10.0, 8.0)] {
        for d in 0..=3u8 {
            let p = power(&prj, f, 2, d, rx);
            assert!(p.is_finite(), "{p} at {rx} with D={d}");
        }
    }
}

/// Timing probe for it-09 (`cargo test --release -p wavemap-sim --test diffraction --
/// --ignored --nocapture`).
#[test]
#[ignore = "timing probe, run by hand"]
fn timing_apartment_by_diffraction_order() {
    use std::time::Instant;
    use wavemap_sim::JobControl;
    for doors_open in [false, true] {
        for order in 0..=3u8 {
            let mut prj = apartment_2br();
            prj.settings.max_diffraction_order = order;
            let f = prj.floors[0].id;
            if doors_open {
                for o in prj
                    .floor_mut_by_id(f)
                    .into_iter()
                    .flat_map(|fl| fl.openings.iter_mut())
                {
                    o.open = o.kind == OpeningKind::Door;
                }
            }
            let scene = Scene::compile(prj.floor(f).expect("floor"));
            let req = SimRequest::from_project(&prj, f, Band::Ghz2_4).expect("request");
            // Warm-up run, then the timed one.
            let _ = MODEL.simulate_floor(&scene, &req, &JobControl::new());
            let t = Instant::now();
            let res = MODEL
                .simulate_floor(&scene, &req, &JobControl::new())
                .expect("result");
            let cells = res.cols * res.rows;
            let us = t.elapsed().as_secs_f64() * 1e6 / cells as f64;
            println!(
                "doors open: {doors_open}, R=2 D={order}: {cells} cells, {:?}, {us:.1} us/cell, {} wedges",
                t.elapsed(),
                scene.wedges().len()
            );
        }
    }
}
