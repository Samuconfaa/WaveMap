//! Performance tests (T40, E01) and timing probes. Wall-clock tests are `#[ignore]`: they
//! depend on the machine and are run by hand in release
//! (`cargo test --release -p wavemap-sim --test perf -- --ignored --nocapture`).

use std::sync::Arc;
use std::time::Instant;

use wavemap_core::Band;
use wavemap_core::fixtures::{office_2000m2, reference_150m2};
use wavemap_core::model::Project;
use wavemap_sim::{JobHandle, RayTracing2D, Scene, SimRequest};

fn time_floor(prj: &Project, r: u8, d: u8, grid_m: f64) -> (f64, usize) {
    let mut prj = prj.clone();
    prj.settings.max_reflection_order = r;
    prj.settings.max_diffraction_order = d;
    prj.settings.grid_m = grid_m;
    let f = prj.floors[0].id;
    let scene = Arc::new(Scene::compile(prj.floor(f).expect("floor")));
    let req = Arc::new(SimRequest::from_project(&prj, f, Band::Ghz2_4).expect("request"));
    let t = Instant::now();
    let res = JobHandle::spawn(Arc::new(RayTracing2D), scene, req, None, false)
        .wait()
        .expect("result")
        .result;
    (t.elapsed().as_secs_f64(), res.cols * res.rows)
}

#[test]
#[ignore = "timing probe, run by hand"]
fn timing_budget_plans_by_order() {
    for (name, prj, grid) in [
        ("reference_150m2", reference_150m2(), 0.25),
        ("office_2000m2", office_2000m2(), 1.0),
    ] {
        let scene = Scene::compile(prj.floor(prj.floors[0].id).expect("floor"));
        println!(
            "{name}: {} segments, {} wedges, {} routers, grid {grid} m",
            scene.segments().len(),
            scene.wedges().len(),
            prj.routers.len()
        );
        for (r, d) in [(0, 0), (1, 0), (2, 0), (0, 1), (0, 2), (2, 1), (2, 2)] {
            let (s, cells) = time_floor(&prj, r, d, grid);
            println!(
                "  R={r} D={d}: {cells} cells, {s:.3} s, {:.1} us/cell",
                s * 1e6 / cells as f64
            );
        }
    }
}

fn budgeted(prj: &Project) -> wavemap_sim::SimOutput {
    let f = prj.floors[0].id;
    let scene = Arc::new(Scene::compile(prj.floor(f).expect("floor")));
    let req = Arc::new(SimRequest::from_project(prj, f, Band::Ghz2_4).expect("request"));
    JobHandle::spawn(Arc::new(RayTracing2D), scene, req, None, true)
        .wait()
        .expect("result")
}

/// T40: the reference plan (150 m², 2 routers, 0.25 m, default settings) within the 60 s
/// budget at full quality. Informative: the time depends on the machine.
#[test]
#[ignore = "wall-clock test, run by hand in release"]
fn t40_reference_plan_within_the_budget_at_full_quality() {
    let out = budgeted(&reference_150m2());
    let q = &out.quality;
    println!("T40: {q:?}");
    assert!(q.elapsed_s <= 60.0, "{} s", q.elapsed_s);
    assert!(!q.is_degraded(), "{q:?}");
}

/// E01 with the default 60 s budget: prints the level chosen on this machine.
#[test]
#[ignore = "wall-clock probe, run by hand in release"]
fn e01_large_plan_with_the_default_budget() {
    for d in [2u8, 3] {
        let mut prj = office_2000m2();
        prj.settings.max_diffraction_order = d;
        let out = budgeted(&prj);
        println!(
            "E01 D={d}: {:?}, {} cells",
            out.quality,
            out.result.cols * out.result.rows
        );
        assert!(out.quality.elapsed_s < 2.0 * 60.0);
    }
}

/// The stress plan on disk (`tests/fixtures/stress_2000m2.wmap.json`, also handy to open in
/// the app) is the same as [`office_2000m2`]. `WAVEMAP_WRITE_FIXTURES=1` rewrites it.
#[test]
fn stress_fixture_file_matches_the_code() {
    use wavemap_core::persistence::{load_project, save_project};
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/stress_2000m2.wmap.json");
    if std::env::var_os("WAVEMAP_WRITE_FIXTURES").is_some() {
        save_project(&office_2000m2(), &path).expect("write fixture");
    }
    assert_eq!(load_project(&path).expect("fixture"), office_2000m2());
}
