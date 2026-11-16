//! Calibration state of the app: the imported measurements, the background fit and its result.
//!
//! The fit runs on its own thread on a snapshot of the project (`sim::calibration`); the UI
//! polls a channel and never blocks. Nothing changes in the project until the user applies the
//! result, as one undoable edit.

use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use glam::DVec2;
use wavemap_core::measurements::{MeasurementError, MeasurementSet, parse_measurements};
use wavemap_core::{Band, FloorId, Project};
use wavemap_sim::calibration::{Calibration, calibrate};
use wavemap_sim::{JobControl, SimError};

use crate::state::AppState;

/// Measurements imported from a file.
#[derive(Debug, Clone)]
pub struct Loaded {
    /// File name shown to the user.
    pub file: String,
    /// Raw file, re-validated against the current plan when a fit starts.
    data: Vec<u8>,
    /// Outcome of the last validation.
    pub set: MeasurementSet,
}

/// A finished fit and the inputs it was computed from.
#[derive(Debug, Clone)]
pub struct Done {
    /// Result of the fit.
    pub calibration: Calibration,
    /// Measurements used (indices of the result refer to them).
    pub set: MeasurementSet,
    inputs: Project,
}

struct Running {
    control: Arc<JobControl>,
    receiver: Receiver<Result<Calibration, SimError>>,
    set: MeasurementSet,
    inputs: Project,
}

/// One marker of a measurement on the canvas.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MeasurementMarker {
    /// Position on the floor plan (m).
    pub position: DVec2,
    /// `predicted − measured` after the fit (dB), when a fit of the measurement band exists.
    pub error_db: Option<f64>,
    /// Kept aside to check the fit.
    pub validation: bool,
}

/// Calibration workflow state.
#[derive(Default)]
pub struct CalibRunner {
    /// Imported measurements.
    pub loaded: Option<Loaded>,
    running: Option<Running>,
    /// Last finished fit.
    pub done: Option<Done>,
}

/// The parts of the project that a fit depends on. Rooms, the dead-zone threshold and the
/// sensitivity do not change the predicted powers.
fn fit_inputs(project: &Project) -> Project {
    let mut p = project.clone();
    for f in &mut p.floors {
        f.rooms.clear();
    }
    p.settings.dead_zone_threshold_dbm = -75.0;
    p.settings.sensitivity_dbm = -90.0;
    p.throughput = Default::default();
    p.name.clear();
    p
}

impl CalibRunner {
    /// Validates `data` against `project` and keeps it as the current measurements. A previous
    /// fit is dropped.
    pub fn load(
        &mut self,
        file: &Path,
        data: Vec<u8>,
        project: &Project,
    ) -> Result<(), MeasurementError> {
        let set = parse_measurements(&data, project)?;
        self.cancel();
        self.done = None;
        self.loaded = Some(Loaded {
            file: file
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            data,
            set,
        });
        Ok(())
    }

    /// Forgets the measurements and any fit.
    pub fn unload(&mut self) {
        self.cancel();
        self.loaded = None;
        self.done = None;
    }

    /// Starts a fit of the loaded measurements on a snapshot of the project.
    pub fn start(&mut self, state: &AppState) -> Result<(), MeasurementError> {
        let Some(loaded) = &mut self.loaded else {
            return Ok(());
        };
        // The plan may have changed since the import: validate again.
        loaded.set = parse_measurements(&loaded.data, &state.project)?;
        let set = loaded.set.clone();
        let project = state.project.clone();
        let control = Arc::new(JobControl::new());
        let (tx, receiver) = channel();
        let ctl = Arc::clone(&control);
        let job_set = set.clone();
        let spawned = std::thread::Builder::new()
            .name("wavemap-calib".into())
            .spawn(move || {
                // The receiver may be gone (window closed): nothing to report then.
                let _ = tx.send(calibrate(&project, &job_set, &ctl));
            });
        if spawned.is_err() {
            return Ok(());
        }
        self.done = None;
        self.running = Some(Running {
            control,
            receiver,
            set,
            inputs: fit_inputs(&state.project),
        });
        Ok(())
    }

    /// Requests cancellation of the running fit.
    pub fn cancel(&mut self) {
        if let Some(r) = self.running.take() {
            r.control.cancel();
        }
    }

    /// True while a fit runs.
    pub fn is_running(&self) -> bool {
        self.running.is_some()
    }

    /// Progress of the running fit, `0..=1`.
    pub fn progress(&self) -> f32 {
        self.running.as_ref().map_or(0.0, |r| r.control.progress())
    }

    /// Collects a finished fit. Returns the error of a failed one (not a cancellation).
    pub fn poll(&mut self) -> Option<SimError> {
        let r = self.running.as_ref()?;
        let outcome = match r.receiver.try_recv() {
            Ok(o) => o,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Err(SimError::WorkerLost),
        };
        let r = self.running.take()?;
        match outcome {
            Ok(calibration) => {
                self.done = Some(Done {
                    calibration,
                    set: r.set,
                    inputs: r.inputs,
                });
                None
            }
            Err(SimError::Cancelled) => None,
            Err(e) => Some(e),
        }
    }

    /// True when the project changed (in a way that matters to the fit) after the fit started.
    pub fn is_stale(&self, project: &Project) -> bool {
        self.done
            .as_ref()
            .is_some_and(|d| d.inputs != fit_inputs(project))
    }

    /// Applies the fit to the project as one undoable edit and forgets it.
    pub fn apply(&mut self, state: &mut AppState) -> Result<(), wavemap_core::ValidationError> {
        let Some(done) = self.done.take() else {
            return Ok(());
        };
        let cal = done.calibration.clone();
        let mut out = Ok(());
        state.edit(|p| {
            let mut next = p.clone();
            match cal.apply(&mut next) {
                Ok(()) => *p = next,
                Err(e) => out = Err(e),
            }
        });
        if out.is_err() {
            self.done = Some(done);
        }
        out
    }

    /// Drops the fit without changing the project.
    pub fn discard(&mut self) {
        self.done = None;
    }

    /// Markers of the measurements of `band` on `floor`, with the error after the fit when
    /// available. One band at a time: both bands are often measured at the same points.
    pub fn markers(&self, floor: Option<FloorId>, band: Band) -> Vec<MeasurementMarker> {
        let Some(floor) = floor else {
            return Vec::new();
        };
        if let Some(done) = &self.done {
            let mut out: Vec<MeasurementMarker> = done
                .set
                .accepted
                .iter()
                .filter(|m| m.floor == floor && m.band == band)
                .map(|m| MeasurementMarker {
                    position: m.position,
                    error_db: None,
                    validation: false,
                })
                .collect();
            // Fill in the errors of the fitted bands.
            let on_floor: Vec<usize> = (0..done.set.accepted.len())
                .filter(|&i| {
                    let m = &done.set.accepted[i];
                    m.floor == floor && m.band == band
                })
                .collect();
            for (_, outcome) in &done.calibration.bands {
                let wavemap_sim::calibration::BandOutcome::Fitted(fit) = outcome else {
                    continue;
                };
                for p in &fit.points {
                    if let Some(k) = on_floor.iter().position(|&i| i == p.measurement) {
                        let m = &done.set.accepted[p.measurement];
                        out[k].error_db = Some(p.after_dbm - m.dbm);
                        out[k].validation = !p.training;
                    }
                }
            }
            return out;
        }
        self.loaded
            .iter()
            .flat_map(|l| &l.set.accepted)
            .filter(|m| m.floor == floor && m.band == band)
            .map(|m| MeasurementMarker {
                position: m.position,
                error_db: None,
                validation: false,
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wavemap_core::fixtures::apartment_2br;

    fn csv_for(n: usize) -> Vec<u8> {
        let mut s = String::from("x,y,floor,dbm,band\n");
        for i in 0..n {
            let x = 0.7 + (i % 5) as f64 * 1.0;
            let y = 0.7 + (i / 5) as f64 * 1.3;
            s.push_str(&format!("{x},{y},0,{},2.4\n", -40.0 - i as f64));
        }
        s.into_bytes()
    }

    fn wait(r: &mut CalibRunner) -> Option<SimError> {
        let t0 = std::time::Instant::now();
        while r.is_running() && t0.elapsed().as_secs() < 60 {
            if let Some(e) = r.poll() {
                return Some(e);
            }
            std::thread::yield_now();
        }
        None
    }

    #[test]
    fn fit_runs_in_background_and_apply_is_one_undo_step() {
        let mut state = AppState::new(apartment_2br());
        let mut r = CalibRunner::default();
        let data = csv_for(12);
        r.load(Path::new("/tmp/m.csv"), data, &state.project)
            .unwrap();
        assert_eq!(r.loaded.as_ref().unwrap().file, "m.csv");
        assert_eq!(r.markers(state.floor, Band::Ghz2_4).len(), 12);
        r.start(&state).unwrap();
        assert!(r.is_running());
        assert_eq!(wait(&mut r), None);
        assert!(r.done.as_ref().unwrap().calibration.has_fit());
        assert!(!r.is_stale(&state.project));
        assert!(
            r.markers(state.floor, Band::Ghz2_4)
                .iter()
                .all(|m| m.error_db.is_some())
        );
        // Moving the dead-zone threshold does not make the fit stale; moving a wall does.
        state.edit(|p| p.settings.dead_zone_threshold_dbm = -70.0);
        assert!(!r.is_stale(&state.project));
        let before = state.project.clone();
        r.apply(&mut state).unwrap();
        assert!(r.done.is_none());
        assert_ne!(state.project, before);
        assert!(state.undo());
        assert_eq!(state.project, before);
    }

    #[test]
    fn stale_and_discard() {
        let mut state = AppState::new(apartment_2br());
        let mut r = CalibRunner::default();
        r.load(Path::new("m.csv"), csv_for(12), &state.project)
            .unwrap();
        r.start(&state).unwrap();
        wait(&mut r);
        state.edit(|p| p.floors[0].walls[0].thickness_cm += 1.0);
        assert!(r.is_stale(&state.project));
        let before = state.project.clone();
        r.discard();
        assert!(r.done.is_none());
        assert_eq!(state.project, before);
    }

    #[test]
    fn cancel_leaves_no_result() {
        let state = AppState::new(apartment_2br());
        let mut r = CalibRunner::default();
        r.load(Path::new("m.csv"), csv_for(30), &state.project)
            .unwrap();
        r.start(&state).unwrap();
        r.cancel();
        assert!(!r.is_running());
        assert!(r.done.is_none());
    }

    #[test]
    fn bad_file_keeps_the_previous_measurements() {
        let state = AppState::new(apartment_2br());
        let mut r = CalibRunner::default();
        r.load(Path::new("a.csv"), csv_for(12), &state.project)
            .unwrap();
        let e = r.load(Path::new("b.csv"), b"nope".to_vec(), &state.project);
        assert_eq!(e, Err(MeasurementError::BadHeader));
        assert_eq!(r.loaded.as_ref().unwrap().file, "a.csv");
    }
}
