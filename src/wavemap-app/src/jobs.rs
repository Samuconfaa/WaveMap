//! Orchestration of simulation jobs for the UI: starts a worker, polls it every frame, keeps one
//! result per (floor, band) and prepares what the canvas draws (texture, dead-zone areas) and
//! what the results panel shows (statistics), with caches so nothing heavy runs every frame.
//!
//! No physics here: the scene and the request come from `wavemap-sim`, which works on immutable
//! snapshots, so the project can be edited (or the job cancelled) at any time. Throughput, dead
//! zones and statistics are computed by `wavemap-sim` from the stored powers, so changing the
//! threshold, the sensitivity or the throughput table never needs a new simulation (T36).

use std::sync::Arc;

use eframe::egui::{ColorImage, Context, TextureHandle, TextureId, TextureOptions};
use glam::DVec2;
use wavemap_core::rooms::{DetectedRoom, detect_rooms};
use wavemap_core::{Band, Floor, FloorId, Project, RouterId, ThroughputTable};
use wavemap_sim::deadzone::{CoverageStats, coverage_stats, dead_zone_mask, indoor_mask};
use wavemap_sim::throughput::throughput_grid;
use wavemap_sim::{
    FloorResult, JobHandle, Link, NO_ROUTER, QualityReport, RayTracing2D, Scene, SimError,
    SimRequest,
};

use crate::i18n::t;
use crate::results::{
    ResultView, Scale, ScaleMode, dead_runs, fitted_power_scale, hatch_tile, heat_image,
    power_scale, throughput_scale,
};
use crate::state::AppState;

/// `template` with each `{name}` replaced by its value.
pub fn fill(template: &str, values: &[(&str, String)]) -> String {
    values
        .iter()
        .fold(template.to_owned(), |acc, (name, value)| {
            acc.replace(&format!("{{{name}}}"), value)
        })
}

/// Seconds for the user: one decimal below 10 s, whole seconds above.
fn seconds(s: f64) -> String {
    if s < 10.0 {
        format!("{s:.1}")
    } else {
        format!("{s:.0}")
    }
}

/// What the user is told about the quality of a result: the main line and whether it is a
/// warning (reduced quality or over budget). Only the parameters that changed are listed.
pub fn quality_message(q: &QualityReport) -> (String, bool) {
    let mut parts = Vec::new();
    if q.used.grid_m != q.configured.grid_m {
        parts.push(fill(
            &t("sim.quality.grid"),
            &[("value", format!("{}", q.used.grid_m))],
        ));
    }
    if q.used.reflection_order != q.configured.reflection_order {
        parts.push(fill(
            &t("sim.quality.reflections"),
            &[("value", q.used.reflection_order.to_string())],
        ));
    }
    if q.used.diffraction_order != q.configured.diffraction_order {
        parts.push(fill(
            &t("sim.quality.diffraction"),
            &[("value", q.used.diffraction_order.to_string())],
        ));
    }
    if q.restarts > 0 {
        parts.push(fill(
            &t("sim.quality.restarts"),
            &[("value", q.restarts.to_string())],
        ));
    }
    let budget = q.budget_s.map(seconds).unwrap_or_default();
    if q.over_budget {
        parts.push(fill(
            &t("sim.quality.over_budget"),
            &[
                ("elapsed", seconds(q.elapsed_s)),
                ("budget", budget.clone()),
            ],
        ));
    }
    let head = if q.is_degraded() {
        fill(
            &t("sim.quality.degraded"),
            &[("level", q.level.index().to_string()), ("budget", budget)],
        )
    } else {
        fill(&t("sim.quality.full"), &[("elapsed", seconds(q.elapsed_s))])
    };
    let warn = q.is_degraded() || q.over_budget;
    if parts.is_empty() {
        (head, warn)
    } else {
        (format!("{head}: {}.", parts.join(", ")), warn)
    }
}

/// What a simulation depends on, with the fields that only change the *reading* of the result
/// (sensitivity, dead-zone threshold, room names) neutralised. A result is stale when these
/// differ from the current project, so moving the threshold slider never marks it stale (T36).
#[derive(Debug, Clone, PartialEq)]
struct SimInputs {
    floor: Floor,
    request: SimRequest,
}

impl SimInputs {
    fn of(project: &Project, floor: FloorId, band: Band) -> Option<Self> {
        let mut f = project.floor(floor)?.clone();
        f.rooms.clear();
        let mut request = SimRequest::from_project(project, floor, band).ok()?;
        request.settings.sensitivity_dbm = 0.0;
        request.settings.dead_zone_threshold_dbm = 0.0;
        Some(Self { floor: f, request })
    }
}

/// Dead-zone rectangles `(min, max)` in metres.
pub type DeadAreas = Arc<Vec<(DVec2, DVec2)>>;

/// Everything the throughput grid depends on besides the result.
#[derive(Debug, Clone, PartialEq)]
struct MbpsKey {
    sensitivity_dbm: f64,
    table: ThroughputTable,
}

/// A finished simulation kept for display.
pub struct Finished {
    /// The grid.
    pub result: FloorResult,
    /// Quality level the grid was computed at.
    pub quality: QualityReport,
    /// Router ids in the order of the grid's router indices.
    pub router_ids: Vec<RouterId>,
    inputs: Option<SimInputs>,
    links: Vec<Link>,
    indoor: Vec<bool>,
    stale: bool,
    mbps: Option<(MbpsKey, Arc<Vec<f32>>)>,
    texture: Option<(ResultView, Scale, TextureHandle)>,
    dead: Option<(f64, DeadAreas)>,
    stats: Option<(f64, MbpsKey, Option<CoverageStats>)>,
}

impl Finished {
    /// True when the project changed in a way that affects this result.
    pub fn is_stale(&self) -> bool {
        self.stale
    }

    /// Throughput of every cell for the current sensitivity and table (cached).
    pub fn mbps(&mut self, project: &Project) -> Arc<Vec<f32>> {
        let key = MbpsKey {
            sensitivity_dbm: project.settings.sensitivity_dbm,
            table: project.throughput.clone(),
        };
        match &self.mbps {
            Some((k, grid)) if *k == key => grid.clone(),
            _ => {
                let grid = Arc::new(throughput_grid(
                    &self.result,
                    &self.links,
                    &key.table,
                    key.sensitivity_dbm,
                ));
                self.mbps = Some((key, grid.clone()));
                grid
            }
        }
    }

    /// Colour scale of `view` (the throughput scale follows the best cell; the power scale is
    /// fixed or fitted to the cells inside the rooms, see [`ScaleMode`]).
    pub fn scale(&mut self, project: &Project, view: ResultView, mode: ScaleMode) -> Scale {
        match (view, mode) {
            (ResultView::Throughput, _) => throughput_scale(&self.mbps(project)),
            (ResultView::Power, ScaleMode::Fitted) => {
                fitted_power_scale(&self.result, &self.indoor)
            }
            (ResultView::Power | ResultView::Router, _) => power_scale(),
        }
    }

    /// Image of `view` (for the texture and the CPU export).
    pub fn image(&mut self, project: &Project, view: ResultView, mode: ScaleMode) -> ColorImage {
        let mbps = self.mbps(project);
        let scale = self.scale(project, view, mode);
        heat_image(&self.result, view, &mbps, &scale)
    }

    /// Coverage statistics over the rooms for the current threshold (cached).
    pub fn stats(&mut self, project: &Project) -> Option<CoverageStats> {
        let threshold = project.settings.dead_zone_threshold_dbm;
        let key = MbpsKey {
            sensitivity_dbm: project.settings.sensitivity_dbm,
            table: project.throughput.clone(),
        };
        if let Some((t, k, s)) = &self.stats {
            if *t == threshold && *k == key {
                return *s;
            }
        }
        let mbps = self.mbps(project);
        let s = coverage_stats(&self.result, &self.indoor, threshold, Some(&mbps));
        self.stats = Some((threshold, key, s));
        s
    }

    /// Dead-zone areas for the current threshold (cached).
    pub fn dead_areas(&mut self, threshold_dbm: f64) -> DeadAreas {
        match &self.dead {
            Some((t, runs)) if *t == threshold_dbm => runs.clone(),
            _ => {
                let mask = dead_zone_mask(&self.result, threshold_dbm);
                let runs = Arc::new(dead_runs(&self.result, &mask));
                self.dead = Some((threshold_dbm, runs.clone()));
                runs
            }
        }
    }

    /// Values at the model point `p`: power, throughput and serving router.
    pub fn probe(&mut self, project: &Project, p: DVec2) -> Option<CellInfo> {
        let (col, row) = self.result.cell_at(p)?;
        let i = self.result.index(col, row);
        let r = self.result.best_router[i];
        if r == NO_ROUTER {
            return Some(CellInfo {
                power_dbm: None,
                mbps: 0.0,
                router: None,
            });
        }
        let mbps = self.mbps(project).get(i).copied().unwrap_or(0.0);
        Some(CellInfo {
            power_dbm: Some(self.result.power_dbm[i]),
            mbps,
            router: self.router_ids.get(usize::from(r)).copied(),
        })
    }
}

/// Values of one cell, for the status bar.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CellInfo {
    /// Best-server power, `None` where no router reaches.
    pub power_dbm: Option<f32>,
    /// Estimated throughput.
    pub mbps: f32,
    /// Serving router.
    pub router: Option<RouterId>,
}

/// What the canvas needs to draw a result.
#[derive(Clone)]
pub struct ResultLayer {
    /// Texture of the heatmap.
    pub texture: TextureId,
    /// Repeating texture of the dead-zone hatching.
    pub hatch: TextureId,
    /// Lower-left corner in metres.
    pub origin: DVec2,
    /// Size in metres.
    pub size_m: DVec2,
    /// Dead-zone rectangles in metres.
    pub dead: DeadAreas,
    /// The project changed since the run: drawn faded.
    pub stale: bool,
}

/// A job being computed, with what is needed to keep its result.
struct Running {
    job: JobHandle,
    floor: FloorId,
    band: Band,
    revision: u64,
    inputs: Option<SimInputs>,
    links: Vec<Link>,
    router_ids: Vec<RouterId>,
    rooms: Vec<DetectedRoom>,
}

/// Runs at most one simulation at a time and keeps the last result of each (floor, band).
#[derive(Default)]
pub struct SimRunner {
    running: Option<Running>,
    results: Vec<Finished>,
    checked_revision: Option<u64>,
    hatch: Option<TextureHandle>,
}

impl SimRunner {
    /// True while a job is running.
    pub fn is_running(&self) -> bool {
        self.running.is_some()
    }

    /// Progress of the running job in `[0, 1]`.
    pub fn progress(&self) -> Option<f32> {
        self.running.as_ref().map(|r| r.job.control().progress())
    }

    /// Quality level and restarts of the running job (level 0 = full quality).
    pub fn running_level(&self) -> Option<(u8, u8)> {
        self.running
            .as_ref()
            .map(|r| (r.job.control().level(), r.job.control().restarts()))
    }

    /// The kept result of `floor` at `band`.
    pub fn result(&self, floor: Option<FloorId>, band: Band) -> Option<&Finished> {
        self.results
            .iter()
            .find(|f| Some(f.result.floor) == floor && f.result.band == band)
    }

    /// Mutable access to the kept result of `floor` at `band`.
    pub fn result_mut(&mut self, floor: Option<FloorId>, band: Band) -> Option<&mut Finished> {
        self.results
            .iter_mut()
            .find(|f| Some(f.result.floor) == floor && f.result.band == band)
    }

    /// True when a result for `floor` at `band` is kept (stale or not).
    pub fn has_result_for(&self, floor: Option<FloorId>, band: Band) -> bool {
        self.result(floor, band).is_some()
    }

    /// Starts a simulation of `band` on the floor shown in the canvas. The previous result of
    /// that floor and band stays until the new one is ready.
    pub fn start(&mut self, state: &AppState, band: Band) -> Result<(), SimError> {
        if self.is_running() {
            return Ok(());
        }
        let floor_id = state.floor.ok_or(SimError::FloorNotFound)?;
        let floor = state
            .project
            .floor(floor_id)
            .ok_or(SimError::FloorNotFound)?;
        let scene = Arc::new(Scene::compile(floor));
        let request = SimRequest::from_project(&state.project, floor_id, band)?;
        // E02 / EC-14: nothing to simulate, so no job is started.
        if request.routers.is_empty() {
            return Err(SimError::NoRouters);
        }
        let links = request.links();
        let router_ids = request.routers.iter().map(|r| r.id).collect();
        let job = JobHandle::spawn(Arc::new(RayTracing2D), scene, Arc::new(request), None, true);
        self.running = Some(Running {
            job,
            floor: floor_id,
            band,
            revision: state.revision(),
            inputs: SimInputs::of(&state.project, floor_id, band),
            links,
            router_ids,
            rooms: detect_rooms(&floor.walls),
        });
        Ok(())
    }

    /// Asks the running job to stop.
    pub fn cancel(&self) {
        if let Some(r) = &self.running {
            r.job.cancel();
        }
    }

    /// Collects the result of a finished job. Returns the error worth showing to the user
    /// (a cancellation is not one).
    pub fn poll(&mut self) -> Option<SimError> {
        let outcome = self.running.as_mut()?.job.try_result()?;
        let run = self.running.take()?;
        match outcome {
            Ok(output) => {
                let indoor = indoor_mask(&output.result, &run.rooms);
                self.results
                    .retain(|f| (f.result.floor, f.result.band) != (run.floor, run.band));
                self.results.push(Finished {
                    result: output.result,
                    quality: output.quality,
                    router_ids: run.router_ids,
                    inputs: run.inputs,
                    links: run.links,
                    indoor,
                    stale: false,
                    mbps: None,
                    texture: None,
                    dead: None,
                    stats: None,
                });
                // The project may have changed during the run: check again.
                self.checked_revision = self.checked_revision.filter(|r| *r == run.revision);
                None
            }
            Err(SimError::Cancelled) => None,
            Err(e) => Some(e),
        }
    }

    /// Stops the running job and forgets every result: used when another project replaces the
    /// current one, whose floor ids may match the old ones.
    pub fn reset(&mut self) {
        if let Some(r) = self.running.take() {
            r.job.cancel();
        }
        self.results.clear();
        self.checked_revision = None;
    }

    /// Forgets the result of `floor` at `band`.
    pub fn clear(&mut self, floor: Option<FloorId>, band: Band) {
        self.results
            .retain(|f| !(Some(f.result.floor) == floor && f.result.band == band));
    }

    /// Updates the stale flags after a project change. Cheap when nothing changed.
    pub fn refresh(&mut self, state: &AppState) {
        if self.checked_revision == Some(state.revision()) {
            return;
        }
        self.checked_revision = Some(state.revision());
        for f in &mut self.results {
            let now = SimInputs::of(&state.project, f.result.floor, f.result.band);
            f.stale = now.is_none() || now != f.inputs;
        }
    }

    /// Layer to draw for `floor` at `band` in `view`. Uploads textures when needed.
    pub fn layer(
        &mut self,
        ctx: &Context,
        project: &Project,
        floor: Option<FloorId>,
        band: Band,
        view: ResultView,
        mode: ScaleMode,
    ) -> Option<ResultLayer> {
        let hatch = self
            .hatch
            .get_or_insert_with(|| {
                ctx.load_texture(
                    "dead_zone_hatch",
                    hatch_tile(),
                    TextureOptions::NEAREST_REPEAT,
                )
            })
            .id();
        let f = self.result_mut(floor, band)?;
        let scale = f.scale(project, view, mode);
        let fresh = matches!(&f.texture, Some((v, s, _)) if *v == view && *s == scale);
        if !fresh {
            // A grid coarser than configured is smoothed for display only (bilinear filter);
            // the values of the cells are unchanged. The router view is never smoothed.
            let filter = if f.quality.used.grid_m > f.quality.configured.grid_m
                && view != ResultView::Router
            {
                TextureOptions::LINEAR
            } else {
                TextureOptions::NEAREST
            };
            let image = f.image(project, view, mode);
            f.texture = Some((view, scale, ctx.load_texture("sim_result", image, filter)));
        }
        let texture = f.texture.as_ref()?.2.id();
        let dead = f.dead_areas(project.settings.dead_zone_threshold_dbm);
        Some(ResultLayer {
            texture,
            hatch,
            origin: f.result.origin,
            size_m: DVec2::new(f.result.cols as f64, f.result.rows as f64) * f.result.cell_m,
            dead,
            stale: f.stale,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wavemap_core::fixtures::apartment_2br;

    use wavemap_sim::degrade::{Quality, QualityLevel};

    fn report(level: u8, used: (u8, u8, f64), over: bool) -> QualityReport {
        let q = |(r, d, g): (u8, u8, f64)| Quality {
            reflection_order: r,
            diffraction_order: d,
            grid_m: g,
        };
        QualityReport {
            level: QualityLevel::new(level).expect("level"),
            used: q(used),
            configured: q((2, 2, 0.25)),
            restarts: 0,
            budget_s: Some(60.0),
            predicted_s: Some(1.0),
            elapsed_s: 73.2,
            over_budget: over,
        }
    }

    #[test]
    fn fill_replaces_every_placeholder() {
        assert_eq!(
            fill("{a} di {b}, {a}", &[("a", "1".into()), ("b", "5".into())]),
            "1 di 5, 1"
        );
    }

    #[test]
    fn t39_quality_message_lists_only_what_changed() {
        crate::i18n::set_lang(crate::i18n::Lang::It);
        let (full, warn) = quality_message(&report(0, (2, 2, 0.25), false));
        assert!(!warn);
        assert!(full.starts_with("Qualità piena"), "{full}");
        let (msg, warn) = quality_message(&report(3, (1, 1, 0.5), false));
        assert!(warn);
        assert!(msg.contains("livello 3 di 5"), "{msg}");
        assert!(msg.contains("risoluzione ridotta a 0.5 m"), "{msg}");
        assert!(msg.contains("diffrazione limitata a 1"), "{msg}");
        assert!(msg.contains("riflessioni limitate a 1"), "{msg}");
        let (msg, warn) = quality_message(&report(4, (1, 0, 0.5), true));
        assert!(warn);
        assert!(msg.contains("73 s su 60 s"), "{msg}");
    }

    fn finish(runner: &mut SimRunner) {
        let t0 = std::time::Instant::now();
        while runner.is_running() {
            assert!(runner.poll().is_none(), "no error expected");
            assert!(t0.elapsed().as_secs() < 30, "job did not finish");
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }

    /// T69: on the reference apartment at 2.4 GHz the fitted scale spreads the living-room
    /// values over most of the colours, where the fixed scale used a narrow band of them.
    #[test]
    fn t69_fitted_scale_spreads_the_living_room_colours() {
        let state = AppState::new(apartment_2br());
        let mut runner = SimRunner::default();
        runner.start(&state, Band::Ghz2_4).expect("starts");
        finish(&mut runner);
        let f = runner
            .result_mut(state.floor, Band::Ghz2_4)
            .expect("result");
        let fixed = f.scale(&state.project, ResultView::Power, ScaleMode::Fixed);
        let fitted = f.scale(&state.project, ResultView::Power, ScaleMode::Fitted);
        // Living room: x < 6 m, inside the rooms.
        let living: Vec<f32> = (0..f.result.power_dbm.len())
            .filter(|&i| {
                let (col, _) = (i % f.result.cols, i / f.result.cols);
                let x = f.result.origin.x + (col as f64 + 0.5) * f.result.cell_m;
                f.indoor[i] && x < 6.0
            })
            .map(|i| f.result.power_dbm[i])
            .collect();
        assert!(living.len() > 100);
        let spread = |s: &Scale| {
            let ts: Vec<f32> = living.iter().map(|&v| s.t(v)).collect();
            ts.iter().copied().fold(f32::MIN, f32::max)
                - ts.iter().copied().fold(f32::MAX, f32::min)
        };
        assert!(fitted.max - fitted.min >= 20.0);
        assert!(spread(&fitted) >= 0.4, "fitted spread {}", spread(&fitted));
        println!(
            "living-room spread: fixed {} fitted {}",
            spread(&fixed),
            spread(&fitted)
        );
        assert!(
            spread(&fitted) > spread(&fixed) * 1.5,
            "{} vs {}",
            spread(&fitted),
            spread(&fixed)
        );
    }

    #[test]
    fn b06_reset_forgets_results_and_the_running_job() {
        let state = AppState::new(apartment_2br());
        let mut runner = SimRunner::default();
        runner.start(&state, Band::Ghz2_4).expect("starts");
        finish(&mut runner);
        assert!(runner.has_result_for(state.floor, Band::Ghz2_4));
        runner.start(&state, Band::Ghz5).expect("starts");
        runner.reset();
        assert!(!runner.is_running());
        assert!(!runner.has_result_for(state.floor, Band::Ghz2_4));
        // Another project with the same floor id shows no result of the old one.
        let other = AppState::new_empty("p", "f");
        assert_eq!(other.floor, state.floor);
        for band in Band::ALL {
            assert!(!runner.has_result_for(other.floor, band));
        }
    }

    #[test]
    fn runner_keeps_one_result_per_floor_and_band() {
        let mut state = AppState::new(apartment_2br());
        let mut runner = SimRunner::default();
        runner.start(&state, Band::Ghz2_4).expect("starts");
        assert!(runner.is_running());
        finish(&mut runner);
        runner.start(&state, Band::Ghz5).expect("starts");
        finish(&mut runner);
        assert!(runner.has_result_for(state.floor, Band::Ghz2_4));
        assert!(runner.has_result_for(state.floor, Band::Ghz5));
        runner.refresh(&state);
        assert!(
            !runner
                .result(state.floor, Band::Ghz5)
                .expect("kept")
                .is_stale()
        );

        // A real change marks every result of the floor stale.
        let f = state.floor.expect("floor");
        let wall = state.project.floor(f).expect("floor").walls[0].id;
        assert!(state.edit(|p| p.remove_wall(f, wall)), "removed");
        runner.refresh(&state);
        assert!(
            runner
                .result(state.floor, Band::Ghz2_4)
                .expect("kept")
                .is_stale()
        );
        runner.clear(state.floor, Band::Ghz2_4);
        assert!(!runner.has_result_for(state.floor, Band::Ghz2_4));
        assert!(runner.has_result_for(state.floor, Band::Ghz5));
    }

    #[test]
    fn t36_threshold_and_sensitivity_changes_keep_the_result_fresh() {
        let mut state = AppState::new(apartment_2br());
        let mut runner = SimRunner::default();
        runner.start(&state, Band::Ghz5).expect("starts");
        finish(&mut runner);
        let floor = state.floor;
        let before = runner
            .result(floor, Band::Ghz5)
            .expect("kept")
            .result
            .clone();
        let stats0 = runner
            .result_mut(floor, Band::Ghz5)
            .expect("kept")
            .stats(&state.project)
            .expect("stats");

        // The apartment is small (-45..-24 dBm at 5 GHz): -42 dBm leaves some cells out.
        state.edit(|p| p.settings.dead_zone_threshold_dbm = -42.0);
        state.edit(|p| p.settings.sensitivity_dbm = -70.0);
        state.edit(|p| p.throughput.mac_efficiency = 0.5);
        runner.refresh(&state);
        let f = runner.result_mut(floor, Band::Ghz5).expect("kept");
        assert!(!f.is_stale(), "reading parameters do not need a new run");
        assert_eq!(f.result, before, "the grid is not recomputed");
        let stats1 = f.stats(&state.project).expect("stats");
        assert!(stats1.covered_fraction < stats0.covered_fraction);
        assert!(stats1.mean_mbps < stats0.mean_mbps);
    }

    #[test]
    fn probe_reports_power_throughput_and_router() {
        let state = AppState::new(apartment_2br());
        let mut runner = SimRunner::default();
        runner.start(&state, Band::Ghz5).expect("starts");
        finish(&mut runner);
        let router = state.project.routers[0].clone();
        let f = runner.result_mut(state.floor, Band::Ghz5).expect("kept");
        let info = f
            .probe(&state.project, router.position + DVec2::new(1.0, 0.3))
            .expect("inside the grid");
        assert_eq!(info.router, Some(router.id));
        assert!(info.power_dbm.expect("served") > -60.0);
        assert!(info.mbps > 0.0);
        assert!(
            f.probe(&state.project, DVec2::new(-100.0, -100.0))
                .is_none()
        );
    }

    #[test]
    fn cancelled_job_leaves_project_and_result_unchanged() {
        let state = AppState::new(apartment_2br());
        let before = state.project.clone();
        let mut runner = SimRunner::default();
        runner.start(&state, Band::Ghz2_4).expect("starts");
        runner.cancel();
        let t0 = std::time::Instant::now();
        while runner.is_running() {
            let _ = runner.poll();
            assert!(t0.elapsed().as_secs() < 5);
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert_eq!(state.project, before);
        // A cancelled run either never produced a result or finished just before the flag.
        runner.refresh(&state);
        assert!(
            runner
                .result(state.floor, Band::Ghz2_4)
                .is_none_or(|f| !f.is_stale())
        );
    }

    /// NFR-04: on the 2000 m² plan, starting, polling and cancelling a job return within one
    /// frame budget (50 ms): the heavy work never runs on the UI thread. Generous limit: the
    /// start compiles the scene of the floor, which is linear in the walls.
    #[test]
    fn nfr04_start_poll_and_cancel_do_not_block_the_ui() {
        let state = AppState::new(wavemap_core::fixtures::office_2000m2());
        let mut runner = SimRunner::default();
        let budget = std::time::Duration::from_millis(50);
        let t0 = std::time::Instant::now();
        runner.start(&state, Band::Ghz2_4).expect("starts");
        assert!(t0.elapsed() < budget, "start took {:?}", t0.elapsed());
        assert!(runner.is_running());
        for _ in 0..20 {
            let t = std::time::Instant::now();
            let _ = runner.poll();
            let _ = runner.progress();
            assert!(t.elapsed() < budget, "poll took {:?}", t.elapsed());
        }
        let t = std::time::Instant::now();
        runner.cancel();
        assert!(t.elapsed() < budget, "cancel took {:?}", t.elapsed());
        let t0 = std::time::Instant::now();
        while runner.is_running() {
            let _ = runner.poll();
            assert!(t0.elapsed().as_secs() < 5, "cancelled job did not stop");
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }

    #[test]
    fn e02_starting_without_routers_reports_the_error_and_starts_no_job() {
        let mut project = apartment_2br();
        project.routers.clear();
        let state = AppState::new(project);
        let mut runner = SimRunner::default();
        assert_eq!(runner.start(&state, Band::Ghz2_4), Err(SimError::NoRouters));
        assert!(!runner.is_running());
        assert!(runner.poll().is_none());
        assert_eq!(SimError::NoRouters.i18n_key(), "sim.err.no_routers");
    }

    /// E08: editing the plan while a job runs marks its result stale once it arrives.
    #[test]
    fn e08_edit_during_the_run_marks_the_result_stale() {
        let mut state = AppState::new(apartment_2br());
        let mut runner = SimRunner::default();
        runner.start(&state, Band::Ghz2_4).expect("starts");
        let f = state.floor.expect("floor");
        state.edit(|p| p.floors[0].walls[0].thickness_cm += 2.0);
        assert_eq!(state.floor, Some(f));
        finish(&mut runner);
        runner.refresh(&state);
        assert!(
            runner
                .result(state.floor, Band::Ghz2_4)
                .expect("kept")
                .is_stale()
        );
        // Undoing the edit makes the same result current again.
        assert!(state.undo());
        runner.refresh(&state);
        assert!(
            !runner
                .result(state.floor, Band::Ghz2_4)
                .expect("kept")
                .is_stale()
        );
    }
}
