//! Analytic tests of the direct-path model (T10-T12, T14-T17, T24-T26, T28, T37, T38).
//! Every expected value is computed by hand from the formulas in `docs/architecture.md`.

use std::sync::Arc;
use std::time::{Duration, Instant};

use glam::DVec2;
use wavemap_core::fixtures::{add_rect_walls, apartment_2br, townhouse_2floor};
use wavemap_core::model::{AntennaPattern, FloorId, Project, RouterSpec};
use wavemap_core::{Band, Material};
use wavemap_sim::pathloss::fspl_1m_db;
use wavemap_sim::{
    JobControl, JobHandle, NO_ROUTER, PropagationModel, RayTracing2D, Scene, SimError, SimRequest,
};

const MODEL: RayTracing2D = RayTracing2D;

fn v(x: f64, y: f64) -> DVec2 {
    DVec2::new(x, y)
}

/// One floor without walls and one router (20 dBm, 3 dBi, omni) at the origin, 1.0 m high:
/// same height as the receiver, so the 3D distance equals the 2D one.
fn open_air() -> (Project, FloorId) {
    let mut prj = Project::new("open air");
    let f = prj
        .add_floor("f", 0.0, Material::ReinforcedConcrete)
        .expect("floor");
    prj.add_router(f, "r", v(0.0, 0.0), 1.0, 0.0, RouterSpec::generic())
        .expect("router");
    (prj, f)
}

fn power(prj: &Project, floor: FloorId, band: Band, router: usize, rx: DVec2) -> f64 {
    let scene = Scene::compile(prj.floor(floor).expect("floor"));
    let req = SimRequest::from_project(prj, floor, band).expect("request");
    MODEL.received_power_dbm(&scene, &req, router, rx)
}

/// `P_tx + G − FSPL(1 m) − 10 n log10(d)` for the generic router (20 dBm, 3 dBi).
fn free_space(band: Band, n: f64, d: f64) -> f64 {
    23.0 - fspl_1m_db(band.default_frequency_ghz()) - 10.0 * n * d.log10()
}

#[test]
fn t14_free_space_2_4_ghz_at_5_m() {
    let (prj, f) = open_air();
    let p = power(&prj, f, Band::Ghz2_4, 0, v(5.0, 0.0));
    assert!((p - (-31.2)).abs() < 0.1, "{p}");
    assert!((p - free_space(Band::Ghz2_4, 2.0, 5.0)).abs() < 1e-9);
}

#[test]
fn t15_free_space_5_ghz_at_5_m() {
    let (prj, f) = open_air();
    let p = power(&prj, f, Band::Ghz5, 0, v(5.0, 0.0));
    assert!((p - (-38.3)).abs() < 0.1, "{p}");
}

#[test]
fn t16_exponent_three_adds_ten_db_at_10_m() {
    let (mut prj, f) = open_air();
    let base = power(&prj, f, Band::Ghz2_4, 0, v(10.0, 0.0));
    prj.settings.path_loss_exponent.set(Band::Ghz2_4, 3.0);
    let n3 = power(&prj, f, Band::Ghz2_4, 0, v(10.0, 0.0));
    assert!((base - n3 - 10.0).abs() < 1e-9, "{base} {n3}");
}

/// A wall across the path at `x = 2.5`. Direct path only: these tests check the wall loss
/// formula, and the wall's free ends would otherwise add diffracted rays.
fn with_wall(material: Material, thickness_cm: f64) -> (Project, FloorId) {
    let (mut prj, f) = open_air();
    prj.settings.max_reflection_order = 0;
    prj.settings.max_diffraction_order = 0;
    prj.add_wall(f, v(2.5, -5.0), v(2.5, 5.0), material, thickness_cm)
        .expect("wall");
    (prj, f)
}

#[test]
fn t17_single_drywall_wall_costs_three_db() {
    let (open, f) = open_air();
    let (walled, fw) = with_wall(Material::Drywall, 10.0);
    let a = power(&open, f, Band::Ghz2_4, 0, v(5.0, 0.0));
    let b = power(&walled, fw, Band::Ghz2_4, 0, v(5.0, 0.0));
    assert!((a - b - 3.0).abs() < 1e-9, "{a} {b}");
}

#[test]
fn t10_loss_scales_with_thickness_and_attenuation() {
    let (open, f) = open_air();
    let free = power(&open, f, Band::Ghz2_4, 0, v(5.0, 0.0));
    // Brick at 2.4 GHz: 0.70 dB/cm; 12 cm -> 8.4 dB.
    let (brick, fb) = with_wall(Material::Brick, 12.0);
    let b = power(&brick, fb, Band::Ghz2_4, 0, v(5.0, 0.0));
    assert!((free - b - 8.4).abs() < 1e-9);
    // 5 GHz uses the 5 GHz column: 1.00 dB/cm -> 12 dB.
    let free5 = power(&open, f, Band::Ghz5, 0, v(5.0, 0.0));
    let b5 = power(&brick, fb, Band::Ghz5, 0, v(5.0, 0.0));
    assert!((free5 - b5 - 12.0).abs() < 1e-9);
}

#[test]
fn t11_grazing_crossing_is_capped_at_five_times() {
    // A long wall crossed by a ray 3 degrees off its direction: cos ~ 0.05 -> factor 5.
    let (mut prj, f) = open_air();
    prj.add_wall(f, v(2.5, -500.0), v(2.5, 500.0), Material::Drywall, 10.0)
        .expect("wall");
    let rx = v(5.0, 5.0 * 87f64.to_radians().tan());
    let d = rx.length();
    let p = power(&prj, f, Band::Ghz2_4, 0, rx);
    let expected = free_space(Band::Ghz2_4, 2.0, d) - 0.30 * 10.0 / 0.2;
    assert!((p - expected).abs() < 1e-6, "{p} vs {expected}");
}

#[test]
fn t12_changed_table_value_is_used() {
    let (mut prj, f) = with_wall(Material::Drywall, 10.0);
    let before = power(&prj, f, Band::Ghz2_4, 0, v(5.0, 0.0));
    prj.attenuation
        .set_db_per_cm(Material::Drywall, Band::Ghz2_4, 0.5)
        .expect("valid value");
    let after = power(&prj, f, Band::Ghz2_4, 0, v(5.0, 0.0));
    assert!((before - after - 2.0).abs() < 1e-9, "3 dB became 5 dB");
}

#[test]
fn open_door_does_not_attenuate_but_closed_one_does() {
    let mut prj = apartment_2br();
    prj.settings.max_reflection_order = 0; // direct path only
    prj.settings.max_diffraction_order = 0;
    let f = prj.floors[0].id;
    // First door: wall x = 6, offset 1.5..2.4 -> y = 1.95 is in the middle.
    let router = prj.routers[0].id;
    prj.routers.retain(|r| r.id != router);
    prj.add_router(f, "r", v(3.0, 1.95), 1.0, 0.0, RouterSpec::generic())
        .expect("router");
    let rx = v(8.0, 1.95);
    let closed = power(&prj, f, Band::Ghz2_4, 0, rx);
    let door = prj.floors[0]
        .openings
        .iter()
        .find(|o| o.material == Material::Wood)
        .map(|o| o.id)
        .expect("door");
    prj.floor_mut_by_id(f)
        .and_then(|fl| fl.openings.iter_mut().find(|o| o.id == door))
        .expect("opening")
        .open = true;
    let open = power(&prj, f, Band::Ghz2_4, 0, rx);
    // Wood 0.40 dB/cm x 4 cm = 1.6 dB when closed; nothing when open.
    assert!((open - closed - 1.6).abs() < 1e-9, "{open} {closed}");
    assert!((open - free_space(Band::Ghz2_4, 2.0, 5.0)).abs() < 1e-9);
}

#[test]
fn t24_best_server_is_the_strongest_with_its_index() {
    let mut prj = Project::new("two routers");
    let f = prj.add_floor("f", 0.0, Material::Brick).expect("floor");
    add_rect_walls(&mut prj, f, (0.0, 0.0), (20.0, 4.0), Material::Brick);
    prj.add_router(f, "left", v(2.0, 2.0), 1.0, 0.0, RouterSpec::generic())
        .expect("router");
    prj.add_router(f, "right", v(18.0, 2.0), 1.0, 0.0, RouterSpec::generic())
        .expect("router");
    let scene = Scene::compile(prj.floor(f).expect("floor"));
    let req = SimRequest::from_project(&prj, f, Band::Ghz2_4).expect("request");
    let res = MODEL
        .simulate_floor(&scene, &req, &JobControl::new())
        .expect("result");
    let at = |p: DVec2| {
        let (c, r) = res.cell_at(p).expect("inside");
        (
            res.best_router[res.index(c, r)],
            res.power_dbm[res.index(c, r)],
        )
    };
    assert_eq!(at(v(3.0, 2.0)).0, 0);
    assert_eq!(at(v(17.0, 2.0)).0, 1);
    // The reported power is the maximum of the two single-router powers.
    let rx = res.cell_center(
        res.cell_at(v(5.0, 2.0)).expect("inside").0,
        res.cell_at(v(5.0, 2.0)).expect("inside").1,
    );
    let best = (0..2)
        .map(|i| MODEL.received_power_dbm(&scene, &req, i, rx))
        .fold(f64::NEG_INFINITY, f64::max);
    assert!((f64::from(at(v(5.0, 2.0)).1) - best).abs() < 1e-4);
    assert!(res.best_router.iter().all(|&b| b != NO_ROUTER));
}

#[test]
fn t24_tie_goes_to_the_lowest_index() {
    let mut prj = Project::new("twins");
    let f = prj.add_floor("f", 0.0, Material::Brick).expect("floor");
    add_rect_walls(&mut prj, f, (0.0, 0.0), (10.0, 4.0), Material::Brick);
    for name in ["a", "b"] {
        prj.add_router(f, name, v(5.0, 2.0), 1.0, 0.0, RouterSpec::generic())
            .expect("router");
    }
    let scene = Scene::compile(prj.floor(f).expect("floor"));
    let req = SimRequest::from_project(&prj, f, Band::Ghz2_4).expect("request");
    let res = MODEL
        .simulate_floor(&scene, &req, &JobControl::new())
        .expect("result");
    assert!(res.best_router.iter().all(|&b| b == 0));
}

#[test]
fn t25_other_floor_adds_slab_loss_and_3d_distance() {
    let mut prj = townhouse_2floor();
    prj.settings.max_reflection_order = 0; // direct path only
    prj.settings.max_diffraction_order = 0;
    let ground = prj.floors[0].id;
    let upper = prj.floors[1].id;
    // Router: ground floor (2, 3), 1.5 m high -> z = 1.5. Receiver: upper floor, 1.0 m above
    // the 3 m level -> z = 4.0. Slab below the upper floor: concrete, 18 dB at 2.4 GHz.
    // Receiver at (2, 3) on a spot with no wall in between: 2D distance 0, dz = 2.5.
    let p = power(&prj, upper, Band::Ghz2_4, 0, v(2.0, 3.0));
    let d3: f64 = 2.5;
    let expected = 23.0 - fspl_1m_db(2.45) - 20.0 * d3.max(1.0).log10() - 18.0;
    assert!((p - expected).abs() < 1e-9, "{p} vs {expected}");
    // Same position on the router's own floor: no slab.
    let same = power(&prj, ground, Band::Ghz2_4, 0, v(2.0, 3.0));
    assert!(same > p + 17.9);
    // Horizontal offset adds distance: 3D hypotenuse.
    let q = power(&prj, upper, Band::Ghz2_4, 0, v(2.0, 3.0) + v(3.0, 0.0));
    let d = (3.0f64.powi(2) + 2.5f64.powi(2)).sqrt();
    let expected_q = 23.0 - fspl_1m_db(2.45) - 20.0 * d.log10() - 18.0;
    assert!((q - expected_q).abs() < 1e-9, "{q} vs {expected_q}");
}

#[test]
fn t26_router_height_changes_the_3d_distance() {
    let (mut prj, f) = open_air();
    let low = power(&prj, f, Band::Ghz2_4, 0, v(5.0, 0.0));
    prj.routers[0].height_m = 3.0;
    let high = power(&prj, f, Band::Ghz2_4, 0, v(5.0, 0.0));
    let d = (25.0f64 + 4.0).sqrt();
    assert!((high - free_space(Band::Ghz2_4, 2.0, d)).abs() < 1e-9);
    assert!(high < low);
}

#[test]
fn t28_sector_router_is_weaker_off_beam() {
    let (mut prj, f) = open_air();
    prj.routers[0].spec.pattern = AntennaPattern::Directional {
        beamwidth_deg: 60.0,
        front_to_back_db: 20.0,
    };
    let front = power(&prj, f, Band::Ghz2_4, 0, v(5.0, 0.0));
    let behind = power(&prj, f, Band::Ghz2_4, 0, v(-5.0, 0.0));
    let half = 5.0;
    let edge = power(
        &prj,
        f,
        Band::Ghz2_4,
        0,
        v(
            half * 30f64.to_radians().cos(),
            half * 30f64.to_radians().sin(),
        ),
    );
    assert!(
        (front - free_space(Band::Ghz2_4, 2.0, 5.0)).abs() < 1e-9,
        "front is the peak"
    );
    assert!((front - behind - 20.0).abs() < 1e-9);
    assert!((front - edge - 3.0).abs() < 1e-9);
    // Rotating the router by 180 degrees swaps front and back.
    prj.routers[0].rotation_deg = 180.0;
    let rotated = power(&prj, f, Band::Ghz2_4, 0, v(-5.0, 0.0));
    assert!((rotated - front).abs() < 1e-9);
}

fn big_job(grid_m: f64) -> (Arc<Scene>, Arc<SimRequest>) {
    let mut prj = apartment_2br();
    prj.settings.grid_m = grid_m;
    let f = prj.floors[0].id;
    let scene = Arc::new(Scene::compile(prj.floor(f).expect("floor")));
    let req = Arc::new(SimRequest::from_project(&prj, f, Band::Ghz2_4).expect("request"));
    (scene, req)
}

#[test]
fn t37_progress_is_monotonic_up_to_100_percent() {
    let (scene, req) = big_job(0.05);
    let mut job = JobHandle::spawn(Arc::new(RayTracing2D), scene, req, Some(2), false);
    let mut last = 0.0f32;
    let result = loop {
        let p = job.control().progress();
        assert!(p >= last, "progress went back: {last} -> {p}");
        assert!((0.0..=1.0).contains(&p));
        last = p;
        if let Some(r) = job.try_result() {
            break r;
        }
        std::thread::sleep(Duration::from_millis(1));
    };
    result.expect("completed");
    assert!((job.control().progress() - 1.0).abs() < 1e-6);
}

#[test]
fn t38_cancel_stops_the_job_and_leaves_the_project_untouched() {
    let prj = apartment_2br();
    let snapshot = prj.clone();
    let f = prj.floors[0].id;
    let mut fine = prj.clone();
    fine.settings.grid_m = 0.05;
    // Many routers keep the job busy long enough to be cancelled in the middle.
    for i in 0..40 {
        fine.add_router(
            f,
            "extra",
            v(1.0 + f64::from(i) * 0.7, 1.0),
            1.0,
            0.0,
            RouterSpec::generic(),
        )
        .expect("router");
    }
    let scene = Arc::new(Scene::compile(fine.floor(f).expect("floor")));
    let req = Arc::new(SimRequest::from_project(&fine, f, Band::Ghz2_4).expect("request"));
    let job = JobHandle::spawn(Arc::new(RayTracing2D), scene, req, Some(1), false);
    while job.control().progress() <= 0.0 {
        std::thread::sleep(Duration::from_millis(1));
    }
    let t0 = Instant::now();
    job.cancel();
    let result = job.wait();
    assert_eq!(result.err(), Some(SimError::Cancelled));
    assert!(t0.elapsed() < Duration::from_secs(1));
    assert_eq!(prj, snapshot, "the project is never touched by a job");
}

#[test]
fn result_does_not_depend_on_the_number_of_threads() {
    let (scene, req) = big_job(0.1);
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
    assert_eq!(run(1), run(4));
}

#[test]
fn errors_are_reported_not_panicked() {
    let (prj, f) = open_air();
    let scene = Scene::compile(prj.floor(f).expect("floor"));
    let req = SimRequest::from_project(&prj, f, Band::Ghz2_4).expect("request");
    assert_eq!(
        MODEL.simulate_floor(&scene, &req, &JobControl::new()).err(),
        Some(SimError::EmptyFloor)
    );
    let mut no_router = apartment_2br();
    no_router.routers.clear();
    let f2 = no_router.floors[0].id;
    let scene = Scene::compile(no_router.floor(f2).expect("floor"));
    let req = SimRequest::from_project(&no_router, f2, Band::Ghz2_4).expect("request");
    assert_eq!(
        MODEL.simulate_floor(&scene, &req, &JobControl::new()).err(),
        Some(SimError::NoRouters)
    );
    assert_eq!(
        SimRequest::from_project(&prj, FloorId(9999), Band::Ghz2_4).err(),
        Some(SimError::FloorNotFound)
    );
}
