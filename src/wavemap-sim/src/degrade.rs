//! Controlled degradation (spec F3.6, `docs/architecture.md`, "Degradazione controllata").
//!
//! Before a budgeted run a probe of [`PROBE_CELLS`] cells estimates the time of each quality
//! level, and the first level whose estimate is within [`TARGET_FRACTION`] of the budget is
//! used. While the run goes, the job control projects the total time from the rows done (see
//! [`crate::job::in_check_window`]); a run that would exceed the budget stops and starts again
//! at the next level, at most [`MAX_RESTARTS`] times. The lowest level always completes, with
//! a warning when it is over budget too.
//!
//! The levels are caps on the user's settings: a level never raises an order or refines the
//! grid. The chosen level depends on the speed of the machine, so a budgeted run is
//! deterministic for a given level, not across machines; an unbudgeted run uses the settings
//! as they are.

use std::time::{Duration, Instant};

use glam::DVec2;
use wavemap_core::SimSettings;
use wavemap_core::settings::MAX_GRID_M;

use crate::job::JobControl;
use crate::model_trait::{FloorResult, PropagationModel, SimError, SimRequest};
use crate::scene::Scene;

/// Cells evaluated by the cost probe.
pub const PROBE_CELLS: usize = 64;
/// A level is chosen when its estimate is at most this fraction of the budget.
pub const TARGET_FRACTION: f64 = 0.8;
/// Most restarts at a lower level during one run.
pub const MAX_RESTARTS: u8 = 2;

/// Quality level, `L0` (the settings as they are) to `L5` (the coarsest).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct QualityLevel(u8);

/// Caps of each level: reflection order, diffraction order, grid factor. `L0` caps nothing:
/// it is the configuration as it is (orders 2 and 2 with the defaults).
const LEVELS: [(u8, u8, f64); 6] = [
    (u8::MAX, u8::MAX, 1.0),
    (2, 1, 1.0),
    (1, 1, 1.0),
    (1, 1, 2.0),
    (1, 0, 2.0),
    (0, 0, 4.0),
];

impl QualityLevel {
    /// Full quality: the settings unchanged.
    pub const FULL: Self = Self(0);
    /// The coarsest level.
    pub const LOWEST: Self = Self(LEVELS.len() as u8 - 1);

    /// Level number `i`, if it exists.
    pub fn new(i: u8) -> Option<Self> {
        (usize::from(i) < LEVELS.len()).then_some(Self(i))
    }

    /// Level number (0 = full quality).
    pub fn index(self) -> u8 {
        self.0
    }

    /// The next coarser level.
    pub fn next(self) -> Option<Self> {
        Self::new(self.0 + 1)
    }

    /// `settings` with the caps of this level applied. The grid is multiplied by the level
    /// factor but never beyond [`MAX_GRID_M`] nor below the configured one.
    pub fn apply(self, settings: &SimSettings) -> SimSettings {
        let (r, d, factor) = LEVELS[usize::from(self.0)];
        let mut s = settings.clone();
        s.max_reflection_order = s.max_reflection_order.min(r);
        s.max_diffraction_order = s.max_diffraction_order.min(d);
        s.grid_m = (s.grid_m * factor).min(MAX_GRID_M).max(settings.grid_m);
        s
    }

    /// The next coarser level whose settings differ from this one's (levels that change
    /// nothing for these settings are skipped).
    pub fn next_distinct(self, settings: &SimSettings) -> Option<Self> {
        let here = Quality::of(&self.apply(settings));
        let mut l = self.next();
        while let Some(level) = l {
            if Quality::of(&level.apply(settings)) != here {
                return Some(level);
            }
            l = level.next();
        }
        None
    }
}

/// The parameters a level changes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Quality {
    /// Maximum reflection order.
    pub reflection_order: u8,
    /// Maximum diffraction order.
    pub diffraction_order: u8,
    /// Result grid cell size (m).
    pub grid_m: f64,
}

impl Quality {
    /// The parameters of `settings`.
    pub fn of(settings: &SimSettings) -> Self {
        Self {
            reflection_order: settings.max_reflection_order,
            diffraction_order: settings.max_diffraction_order,
            grid_m: settings.grid_m,
        }
    }
}

/// What the user is told about the quality of a result.
#[derive(Debug, Clone, PartialEq)]
pub struct QualityReport {
    /// Level used.
    pub level: QualityLevel,
    /// Parameters used.
    pub used: Quality,
    /// Parameters the user configured.
    pub configured: Quality,
    /// Restarts at a lower level during the run.
    pub restarts: u8,
    /// Time budget (s), `None` for an unbudgeted run.
    pub budget_s: Option<f64>,
    /// Time the probe predicted for the level first chosen (s).
    pub predicted_s: Option<f64>,
    /// Time the run took, probe included (s).
    pub elapsed_s: f64,
    /// True when even the level used did not fit in the budget.
    pub over_budget: bool,
}

impl QualityReport {
    /// True when the result was computed with coarser parameters than configured.
    pub fn is_degraded(&self) -> bool {
        self.used != self.configured
    }
}

/// A finished simulation and the quality it was computed at.
#[derive(Debug, Clone, PartialEq)]
pub struct SimOutput {
    /// The grid.
    pub result: FloorResult,
    /// Level and parameters used.
    pub quality: QualityReport,
}

/// Wall-clock cost of a probe: preparing the receiver-independent data, then evaluating the
/// probe points (in parallel on the current pool).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProbeCost {
    /// Preparation (s).
    pub prepare_s: f64,
    /// Evaluation of the points (s).
    pub points_s: f64,
    /// Number of points evaluated.
    pub points: usize,
}

impl ProbeCost {
    /// Estimated time (s) of a grid of `cells` cells.
    pub fn estimate_s(&self, cells: usize) -> f64 {
        if self.points == 0 {
            return self.prepare_s;
        }
        self.prepare_s + self.points_s * cells as f64 / self.points as f64
    }
}

/// Grid size `(cols, rows)` of `scene` at cell size `grid_m` (the rule of the models).
pub fn grid_size(scene: &Scene, grid_m: f64) -> (usize, usize) {
    let ext = scene.max() - scene.min();
    let cols = (ext.x / grid_m).ceil().max(1.0) as usize;
    let rows = (ext.y / grid_m).ceil().max(1.0) as usize;
    (cols, rows)
}

/// Centres of up to [`PROBE_CELLS`] cells spread evenly over the grid (an 8 x 8 lattice, fewer
/// on small grids). Deterministic.
pub fn probe_points(scene: &Scene, grid_m: f64) -> Vec<DVec2> {
    let (cols, rows) = grid_size(scene, grid_m);
    let side = (PROBE_CELLS as f64).sqrt() as usize;
    let pick = |n: usize| -> Vec<usize> {
        let k = side.min(n);
        let mut v: Vec<usize> = (0..k).map(|i| (2 * i + 1) * n / (2 * k)).collect();
        v.dedup();
        v
    };
    let origin = scene.min();
    let mut out = Vec::with_capacity(PROBE_CELLS);
    for &r in &pick(rows) {
        for &c in &pick(cols) {
            out.push(origin + DVec2::new(c as f64 + 0.5, r as f64 + 0.5) * grid_m);
        }
    }
    out
}

/// Result of [`choose_level`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Choice {
    /// Level chosen.
    pub level: QualityLevel,
    /// Its estimated time (s).
    pub predicted_s: f64,
    /// False when no level fits and the lowest was taken anyway.
    pub fits: bool,
}

/// First level, from `L0`, whose estimate is at most [`TARGET_FRACTION`] of `budget_s`.
/// `estimate` gives the time (s) of the settings of a level; levels with the same settings as
/// the previous one are not estimated again. An error of `estimate` (cancellation) stops the
/// search.
pub fn choose_level(
    budget_s: f64,
    settings: &SimSettings,
    mut estimate: impl FnMut(&SimSettings) -> Result<f64, SimError>,
) -> Result<Choice, SimError> {
    let target = TARGET_FRACTION * budget_s;
    let mut level = QualityLevel::FULL;
    loop {
        let predicted_s = estimate(&level.apply(settings))?;
        if predicted_s <= target {
            return Ok(Choice {
                level,
                predicted_s,
                fits: true,
            });
        }
        match level.next_distinct(settings) {
            Some(next) => level = next,
            None => {
                return Ok(Choice {
                    level,
                    predicted_s,
                    fits: false,
                });
            }
        }
    }
}

/// Estimated time (s) of simulating `req` with `model`, from a probe on [`probe_points`].
pub fn estimate_s(
    model: &dyn PropagationModel,
    scene: &Scene,
    req: &SimRequest,
    ctl: &JobControl,
) -> Result<f64, SimError> {
    if ctl.is_cancelled() {
        return Err(SimError::Cancelled);
    }
    let grid_m = req.settings.grid_m;
    let points = probe_points(scene, grid_m);
    let cost = model.probe_cost(scene, req, &points);
    if ctl.is_cancelled() {
        return Err(SimError::Cancelled);
    }
    let (cols, rows) = grid_size(scene, grid_m);
    Ok(cost.estimate_s(cols * rows))
}

/// Simulates `req` with `model`. With `budgeted`, keeps to `req.settings.time_budget_s` by
/// choosing and, if needed, lowering the quality level; otherwise runs the settings as they
/// are. Progress, level and restarts are reported through `ctl`.
pub fn run_budgeted(
    model: &dyn PropagationModel,
    scene: &Scene,
    req: &SimRequest,
    ctl: &JobControl,
    budgeted: bool,
) -> Result<SimOutput, SimError> {
    let started = Instant::now();
    let configured = Quality::of(&req.settings);
    if !budgeted {
        ctl.watch_budget(None);
        ctl.set_level(QualityLevel::FULL.index(), 0);
        let result = model.simulate_floor(scene, req, ctl)?;
        return Ok(SimOutput {
            result,
            quality: QualityReport {
                level: QualityLevel::FULL,
                used: configured,
                configured,
                restarts: 0,
                budget_s: None,
                predicted_s: None,
                elapsed_s: started.elapsed().as_secs_f64(),
                over_budget: false,
            },
        });
    }
    let budget_s = req.settings.time_budget_s;
    let mut level_req = req.clone();
    let choice = choose_level(budget_s, &req.settings, |s| {
        level_req.settings = s.clone();
        estimate_s(model, scene, &level_req, ctl)
    })?;
    let mut level = choice.level;
    let mut restarts = 0u8;
    loop {
        level_req.settings = level.apply(&req.settings);
        let next = level.next_distinct(&req.settings);
        let can_restart = restarts < MAX_RESTARTS && next.is_some();
        ctl.set_level(level.index(), restarts);
        ctl.watch_budget(can_restart.then(|| Duration::from_secs_f64(budget_s)));
        match model.simulate_floor(scene, &level_req, ctl) {
            Ok(result) => {
                ctl.watch_budget(None);
                let elapsed_s = started.elapsed().as_secs_f64();
                return Ok(SimOutput {
                    result,
                    quality: QualityReport {
                        level,
                        used: Quality::of(&level_req.settings),
                        configured,
                        restarts,
                        budget_s: Some(budget_s),
                        predicted_s: Some(choice.predicted_s),
                        elapsed_s,
                        over_budget: !choice.fits || elapsed_s > budget_s,
                    },
                });
            }
            Err(SimError::OverBudget) => match next {
                Some(n) => {
                    level = n;
                    restarts += 1;
                }
                None => return Err(SimError::OverBudget),
            },
            Err(e) => {
                ctl.watch_budget(None);
                return Err(e);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_follow_the_architecture_table() {
        let s = SimSettings::default();
        let q = |i: u8| Quality::of(&QualityLevel::new(i).expect("level").apply(&s));
        let rows: Vec<(u8, u8, f64)> = (0..6)
            .map(|i| {
                let x = q(i);
                (x.reflection_order, x.diffraction_order, x.grid_m)
            })
            .collect();
        assert_eq!(
            rows,
            vec![
                (2, 2, 0.25),
                (2, 1, 0.25),
                (1, 1, 0.25),
                (1, 1, 0.5),
                (1, 0, 0.5),
                (0, 0, 1.0)
            ]
        );
        assert!(QualityLevel::new(6).is_none());
        assert_eq!(QualityLevel::LOWEST.next(), None);
    }

    #[test]
    fn levels_never_raise_the_settings_and_cap_the_grid() {
        let s = SimSettings {
            max_reflection_order: 1,
            max_diffraction_order: 3,
            grid_m: 0.75,
            ..SimSettings::default()
        };
        assert_eq!(
            QualityLevel::FULL.apply(&s),
            s,
            "L0 is the configuration as it is"
        );
        let l1 = QualityLevel::new(1).expect("L1").apply(&s);
        assert_eq!((l1.max_reflection_order, l1.max_diffraction_order), (1, 1));
        assert_eq!(QualityLevel::LOWEST.apply(&s).grid_m, MAX_GRID_M);
        // L1 and L2 only differ in R, which is already 1: L2 is skipped.
        let l1 = QualityLevel::new(1).expect("L1");
        assert_eq!(l1.next_distinct(&s), QualityLevel::new(3));
    }

    #[test]
    fn probe_points_lie_on_cell_centres_inside_the_grid() {
        let mut prj = wavemap_core::model::Project::new("p");
        let f = prj
            .add_floor("f", 0.0, wavemap_core::Material::Brick)
            .expect("floor");
        wavemap_core::fixtures::add_rect_walls(
            &mut prj,
            f,
            (0.0, 0.0),
            (10.0, 5.0),
            wavemap_core::Material::Brick,
        );
        let scene = Scene::compile(prj.floor(f).expect("floor"));
        let pts = probe_points(&scene, 0.25);
        assert_eq!(pts.len(), PROBE_CELLS);
        for p in &pts {
            assert!(p.x > 0.0 && p.x < 10.0 && p.y > 0.0 && p.y < 5.0);
            let frac = (p.x / 0.25).fract();
            assert!((frac - 0.5).abs() < 1e-9, "{p:?}");
        }
        // A 2 x 1 grid gives two points.
        assert_eq!(probe_points(&scene, 5.0).len(), 2);
    }

    #[test]
    fn probe_cost_scales_the_points_to_the_grid() {
        let c = ProbeCost {
            prepare_s: 1.0,
            points_s: 0.5,
            points: 64,
        };
        assert!((c.estimate_s(6400) - 51.0).abs() < 1e-12);
    }
}
