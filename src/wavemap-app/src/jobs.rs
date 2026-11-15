//! Orchestration of simulation jobs for the UI: starts a worker, polls it every frame, keeps the
//! last result and turns it into a texture for the provisional grayscale view.
//!
//! No physics here: the scene and the request come from `wavemap-sim`, which works on immutable
//! snapshots, so the project can be edited (or the job cancelled) at any time.

use std::sync::Arc;

use eframe::egui::{ColorImage, Context, TextureHandle, TextureId, TextureOptions};
use glam::DVec2;
use wavemap_core::{Band, FloorId};
use wavemap_sim::{
    FloorResult, JobHandle, NO_ROUTER, QualityReport, RayTracing2D, Scene, SimError, SimRequest,
};

use crate::i18n::t;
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

/// Power mapped to black in the provisional view (dBm).
pub const GRAY_MIN_DBM: f32 = -100.0;
/// Power mapped to white in the provisional view (dBm).
pub const GRAY_MAX_DBM: f32 = -30.0;

/// Gray level of a power: linear between [`GRAY_MIN_DBM`] (0) and [`GRAY_MAX_DBM`] (255).
pub fn gray_level(dbm: f32) -> u8 {
    let t = ((dbm - GRAY_MIN_DBM) / (GRAY_MAX_DBM - GRAY_MIN_DBM)).clamp(0.0, 1.0);
    (t * 255.0).round() as u8
}

/// Grayscale image of a result. Image row 0 is the top, i.e. the highest `y` of the plan, so
/// the rows of the result grid are flipped.
pub fn gray_image(result: &FloorResult) -> ColorImage {
    let mut bytes = Vec::with_capacity(result.cols * result.rows);
    for row in (0..result.rows).rev() {
        for col in 0..result.cols {
            let i = result.index(col, row);
            let served = result.best_router[i] != NO_ROUTER;
            bytes.push(if served {
                gray_level(result.power_dbm[i])
            } else {
                0
            });
        }
    }
    ColorImage::from_gray([result.cols, result.rows], &bytes)
}

/// A finished simulation kept for display.
pub struct Finished {
    /// The grid.
    pub result: FloorResult,
    /// Quality level the grid was computed at.
    pub quality: QualityReport,
    /// Project revision the simulation was started from.
    pub revision: u64,
    texture: Option<TextureHandle>,
}

/// What the canvas needs to draw the result.
#[derive(Clone, Copy)]
pub struct ResultLayer {
    /// Texture of the grayscale image.
    pub texture: TextureId,
    /// Lower-left corner in metres.
    pub origin: DVec2,
    /// Size in metres.
    pub size_m: DVec2,
}

/// Runs at most one simulation at a time and keeps the last result.
#[derive(Default)]
pub struct SimRunner {
    job: Option<JobHandle>,
    started_rev: u64,
    finished: Option<Finished>,
}

impl SimRunner {
    /// True while a job is running.
    pub fn is_running(&self) -> bool {
        self.job.is_some()
    }

    /// Progress of the running job in `[0, 1]`.
    pub fn progress(&self) -> Option<f32> {
        self.job.as_ref().map(|j| j.control().progress())
    }

    /// Quality level and restarts of the running job (level 0 = full quality).
    pub fn running_level(&self) -> Option<(u8, u8)> {
        self.job
            .as_ref()
            .map(|j| (j.control().level(), j.control().restarts()))
    }

    /// Quality of the kept result of `floor`, if any.
    pub fn quality_for(&self, floor: Option<FloorId>) -> Option<&QualityReport> {
        self.finished
            .as_ref()
            .filter(|f| Some(f.result.floor) == floor)
            .map(|f| &f.quality)
    }

    /// Starts a simulation of the floor shown in the canvas. Replaces nothing until it ends.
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
        let request = Arc::new(SimRequest::from_project(&state.project, floor_id, band)?);
        self.started_rev = state.revision();
        self.job = Some(JobHandle::spawn(
            Arc::new(RayTracing2D),
            scene,
            request,
            None,
            true,
        ));
        Ok(())
    }

    /// Asks the running job to stop.
    pub fn cancel(&self) {
        if let Some(j) = &self.job {
            j.cancel();
        }
    }

    /// Collects the result of a finished job. Returns the error worth showing to the user
    /// (a cancellation is not one).
    pub fn poll(&mut self) -> Option<SimError> {
        let outcome = self.job.as_mut()?.try_result()?;
        self.job = None;
        match outcome {
            Ok(output) => {
                self.finished = Some(Finished {
                    result: output.result,
                    quality: output.quality,
                    revision: self.started_rev,
                    texture: None,
                });
                None
            }
            Err(SimError::Cancelled) => None,
            Err(e) => Some(e),
        }
    }

    /// Forgets the last result.
    pub fn clear(&mut self) {
        self.finished = None;
    }

    /// True when a result exists but the project changed after it was computed.
    pub fn is_stale(&self, revision: u64) -> bool {
        self.finished
            .as_ref()
            .is_some_and(|f| f.revision != revision)
    }

    /// True when a result for `floor` is kept (stale or not).
    pub fn has_result_for(&self, floor: Option<FloorId>) -> bool {
        self.finished
            .as_ref()
            .is_some_and(|f| Some(f.result.floor) == floor)
    }

    /// Layer to draw for `floor`, if there is a result of that floor computed from `revision`.
    /// Uploads the texture on first use.
    pub fn layer(
        &mut self,
        ctx: &Context,
        floor: Option<FloorId>,
        revision: u64,
    ) -> Option<ResultLayer> {
        let f = self.finished.as_mut()?;
        if Some(f.result.floor) != floor || f.revision != revision {
            return None;
        }
        if f.texture.is_none() {
            // A coarser grid than configured is smoothed for display only (bilinear filter);
            // the values of the cells are unchanged.
            let filter = if f.quality.used.grid_m > f.quality.configured.grid_m {
                TextureOptions::LINEAR
            } else {
                TextureOptions::NEAREST
            };
            f.texture = Some(ctx.load_texture("sim_debug", gray_image(&f.result), filter));
        }
        let texture = f.texture.as_ref()?.id();
        Some(ResultLayer {
            texture,
            origin: f.result.origin,
            size_m: DVec2::new(f.result.cols as f64, f.result.rows as f64) * f.result.cell_m,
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

    #[test]
    fn gray_scale_is_clamped_and_monotonic() {
        assert_eq!(gray_level(-150.0), 0);
        assert_eq!(gray_level(-30.0), 255);
        assert_eq!(gray_level(0.0), 255);
        assert!(gray_level(-60.0) > gray_level(-80.0));
    }

    #[test]
    fn runner_computes_and_keeps_a_result() {
        let state = AppState::new(apartment_2br());
        let mut runner = SimRunner::default();
        runner.start(&state, Band::Ghz2_4).expect("starts");
        assert!(runner.is_running());
        let t0 = std::time::Instant::now();
        while runner.is_running() {
            assert!(runner.poll().is_none(), "no error expected");
            assert!(t0.elapsed().as_secs() < 30, "job did not finish");
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert!(runner.has_result_for(state.floor));
        assert!(!runner.is_stale(state.revision()));
        assert!(runner.is_stale(state.revision() + 1));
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
        assert!(
            runner
                .finished
                .as_ref()
                .is_none_or(|f| f.revision == state.revision())
        );
    }

    #[test]
    fn starting_without_routers_reports_the_error() {
        let mut project = apartment_2br();
        project.routers.clear();
        let state = AppState::new(project);
        let mut runner = SimRunner::default();
        runner.start(&state, Band::Ghz2_4).expect("request builds");
        let t0 = std::time::Instant::now();
        let mut err = None;
        while runner.is_running() {
            err = err.or(runner.poll());
            assert!(t0.elapsed().as_secs() < 5);
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert_eq!(err, Some(SimError::NoRouters));
    }
}
