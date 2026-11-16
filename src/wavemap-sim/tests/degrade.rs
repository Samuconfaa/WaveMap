//! Controlled degradation: level choice (T39), restarts, large plan (E01), too fine grid (E12).
//! Restarts are tested with a fake model whose rows take a known time, so the outcome does not
//! depend on the speed of the machine.

use std::cell::RefCell;
use std::time::Duration;

use glam::DVec2;
use wavemap_core::fixtures::{apartment_2br, office_2000m2};
use wavemap_core::{Band, SimSettings};
use wavemap_sim::degrade::{
    MAX_RESTARTS, ProbeCost, QualityLevel, TARGET_FRACTION, choose_level, run_budgeted,
};
use wavemap_sim::job::fill_rows;
use wavemap_sim::{
    FloorResult, JobControl, PropagationModel, RayTracing2D, Scene, SimError, SimRequest,
};

fn request(prj: &wavemap_core::model::Project) -> (Scene, SimRequest) {
    let f = prj.floors[0].id;
    let scene = Scene::compile(prj.floor(f).expect("floor"));
    let req = SimRequest::from_project(prj, f, Band::Ghz2_4).expect("request");
    (scene, req)
}

#[test]
fn t39_first_level_within_80_percent_of_the_budget_is_chosen() {
    let s = SimSettings::default();
    // Estimated time halves at each level: 200, 100, 50, 25, ... s.
    let seen = RefCell::new(Vec::new());
    let estimate = |x: &SimSettings| {
        let level = seen.borrow().len() as i32;
        seen.borrow_mut()
            .push((x.max_reflection_order, x.max_diffraction_order, x.grid_m));
        Ok(200.0 / 2f64.powi(level))
    };
    let c = choose_level(60.0, &s, estimate).expect("choice");
    // 50 s > 48 s (80% of 60), 25 s fits: L3.
    assert_eq!(c.level, QualityLevel::new(3).expect("L3"));
    assert!(c.fits);
    assert!(c.predicted_s <= TARGET_FRACTION * 60.0);
    assert_eq!(
        seen.into_inner(),
        vec![(2, 2, 0.25), (2, 1, 0.25), (1, 1, 0.25), (1, 1, 0.5)]
    );
}

#[test]
fn t39_when_nothing_fits_the_lowest_level_is_used_with_a_warning() {
    let c = choose_level(60.0, &SimSettings::default(), |_| Ok(1000.0)).expect("choice");
    assert_eq!(c.level, QualityLevel::LOWEST);
    assert!(!c.fits);
}

#[test]
fn t39_levels_that_change_nothing_are_not_probed() {
    let s = SimSettings {
        max_reflection_order: 0,
        max_diffraction_order: 0,
        grid_m: 1.0,
        ..SimSettings::default()
    };
    let mut calls = 0;
    let c = choose_level(60.0, &s, |_| {
        calls += 1;
        Ok(1000.0)
    })
    .expect("choice");
    assert_eq!(calls, 1, "every level is the same as L0 here");
    assert_eq!(c.level, QualityLevel::FULL);
    assert!(!c.fits);
}

#[test]
fn t39_cancellation_during_the_probe_stops_the_choice() {
    let r = choose_level(60.0, &SimSettings::default(), |_| Err(SimError::Cancelled));
    assert_eq!(r.err(), Some(SimError::Cancelled));
}

/// Fake model: 20 rows; each row sleeps `slow` at full diffraction order, 1 ms otherwise. The
/// probe always predicts 0 s, so only the time watch can lower the level.
struct Sleepy {
    slow: Duration,
    slow_below_diffraction: u8,
}

impl PropagationModel for Sleepy {
    fn simulate_floor(
        &self,
        scene: &Scene,
        req: &SimRequest,
        ctl: &JobControl,
    ) -> Result<FloorResult, SimError> {
        let row_time = if req.settings.max_diffraction_order >= self.slow_below_diffraction {
            self.slow
        } else {
            Duration::from_millis(1)
        };
        let (power_dbm, best_router) =
            fill_rows(4, 20, ctl, |_, _, _| std::thread::sleep(row_time))?;
        Ok(FloorResult {
            floor: req.target_floor,
            band: req.band,
            origin: scene.min(),
            cell_m: req.settings.grid_m,
            cols: 4,
            rows: 20,
            power_dbm,
            best_router,
        })
    }

    fn received_power_dbm(&self, _: &Scene, _: &SimRequest, _: usize, _: DVec2) -> f64 {
        0.0
    }

    fn probe_cost(&self, _: &Scene, _: &SimRequest, points: &[DVec2]) -> ProbeCost {
        ProbeCost {
            prepare_s: 0.0,
            points_s: 0.0,
            points: points.len(),
        }
    }
}

fn single_thread<T: Send>(f: impl FnOnce() -> T + Send) -> T {
    rayon::ThreadPoolBuilder::new()
        .num_threads(1)
        .build()
        .expect("pool")
        .install(f)
}

#[test]
fn t39_a_run_over_budget_restarts_at_the_next_level() {
    let (scene, mut req) = request(&apartment_2br());
    req.settings.time_budget_s = 1.0;
    // At D = 2 a row takes 120 ms: 2.4 s in all, over 1 s at the 10% check (2 rows, ~0.24 s),
    // so the run restarts at L1, whose rows are fast. The whole run must stay under the budget
    // with a wide margin: shared CI machines (macOS runners especially) oversleep a lot, and
    // with a 0.3 s budget the total once reached 0.35 s.
    let model = Sleepy {
        slow: Duration::from_millis(120),
        slow_below_diffraction: 2,
    };
    let ctl = JobControl::new();
    let out = single_thread(|| run_budgeted(&model, &scene, &req, &ctl, true)).expect("result");
    let q = &out.quality;
    assert_eq!(q.level, QualityLevel::new(1).expect("L1"));
    assert_eq!(q.restarts, 1);
    assert!(q.is_degraded());
    assert_eq!(q.used.diffraction_order, 1);
    assert_eq!(q.configured.diffraction_order, 2);
    assert!(!q.over_budget, "{q:?}");
    assert_eq!((ctl.level(), ctl.restarts()), (1, 1));
}

#[test]
fn t39_after_two_restarts_the_run_completes_with_a_warning() {
    let (scene, mut req) = request(&apartment_2br());
    req.settings.time_budget_s = 0.2;
    // Every level with D >= 0 is slow: the watch fires twice, then the third level finishes.
    let model = Sleepy {
        slow: Duration::from_millis(30),
        slow_below_diffraction: 0,
    };
    let ctl = JobControl::new();
    let out = single_thread(|| run_budgeted(&model, &scene, &req, &ctl, true)).expect("result");
    let q = &out.quality;
    assert_eq!(q.restarts, MAX_RESTARTS);
    assert_eq!(q.level, QualityLevel::new(2).expect("L2"));
    assert!(q.over_budget, "20 rows x 30 ms is over 0.2 s");
    assert_eq!(out.result.power_dbm.len(), 80);
}

#[test]
fn unbudgeted_run_keeps_the_settings() {
    let (scene, req) = request(&apartment_2br());
    let model = Sleepy {
        slow: Duration::from_millis(1),
        slow_below_diffraction: 0,
    };
    let out = run_budgeted(&model, &scene, &req, &JobControl::new(), false).expect("result");
    assert_eq!(out.quality.level, QualityLevel::FULL);
    assert!(!out.quality.is_degraded());
    assert_eq!(out.quality.budget_s, None);
}

#[test]
fn e01_large_plan_degrades_with_a_warning() {
    // The real model on 2000 m² at 0.25 m takes tens of seconds even on a fast machine; with a
    // 1 s budget the probe must pick a coarser level, whatever the machine.
    let (scene, mut req) = request(&office_2000m2());
    req.settings.time_budget_s = 1.0;
    let ctl = JobControl::new();
    let out = run_budgeted(&RayTracing2D, &scene, &req, &ctl, true).expect("result");
    let q = &out.quality;
    assert!(q.level > QualityLevel::FULL, "{q:?}");
    assert!(q.is_degraded());
    assert!(q.used.grid_m >= q.configured.grid_m);
    assert_eq!(out.result.cell_m, q.used.grid_m);
    assert!(q.predicted_s.is_some());
}

#[test]
fn e12_grid_finer_than_5_cm_is_rejected() {
    let mut prj = apartment_2br();
    prj.settings.grid_m = 0.04;
    let f = prj.floors[0].id;
    let r = SimRequest::from_project(&prj, f, Band::Ghz2_4);
    assert!(matches!(r, Err(SimError::Invalid(_))), "{r:?}");
    prj.settings.grid_m = 0.05;
    assert!(SimRequest::from_project(&prj, f, Band::Ghz2_4).is_ok());
}
