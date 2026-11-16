//! Calibration of the path-loss exponent and of the material attenuations against measured
//! powers, one band at a time (see `docs/architecture.md`, "Calibrazione").
//!
//! Per band: deterministic 80/20 split, objective of [`objective::Problem`], Nelder-Mead with
//! box constraints from 5 deterministic starts (the project values and 4 seeded perturbations),
//! at most [`MAX_EVALS`] evaluations in all. Nothing is written to the project until the user
//! applies the result ([`Calibration::apply`]).

pub mod nelder_mead;
pub mod objective;
pub mod report;

use wavemap_core::Band;
use wavemap_core::error::ValidationError;
use wavemap_core::measurements::{Measurement, MeasurementSet};
use wavemap_core::model::Project;

use self::nelder_mead::{Minimum, Options, minimize};
use self::objective::{Param, Problem};
use self::report::{Report, SEED, SplitMix64, SplitStats, split};
use crate::job::JobControl;
use crate::model_trait::SimError;

pub use self::report::Stats;

/// Fewest measurements of a band for a fit (F5.3).
pub const MIN_MEASUREMENTS: usize = 10;
/// Number of starts of the multi-start search.
pub const STARTS: usize = 5;
/// Evaluation budget of one band, shared by the starts.
pub const MAX_EVALS: usize = 2000;
/// Size of the random perturbation of the extra starts, as a fraction of each box width.
const PERTURBATION: f64 = 0.5;

/// Prediction for one measurement before and after the fit.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PointFit {
    /// Index in [`MeasurementSet::accepted`].
    pub measurement: usize,
    /// True for a training point, false for a validation point.
    pub training: bool,
    /// Predicted power with the project parameters (dBm).
    pub before_dbm: f64,
    /// Predicted power with the calibrated parameters (dBm).
    pub after_dbm: f64,
}

/// Fit of one band.
#[derive(Debug, Clone, PartialEq)]
pub struct BandFit {
    /// Fitted parameters (exponent first).
    pub params: Vec<Param>,
    /// Project values of the parameters.
    pub before: Vec<f64>,
    /// Calibrated values, inside the box.
    pub after: Vec<f64>,
    /// Box of each parameter.
    pub bounds: Vec<(f64, f64)>,
    /// Errors before and after.
    pub report: Report,
    /// Per-measurement predictions.
    pub points: Vec<PointFit>,
    /// Objective evaluations used.
    pub evals: usize,
}

/// Outcome of one band.
#[derive(Debug, Clone, PartialEq)]
pub enum BandOutcome {
    /// Fewer than [`MIN_MEASUREMENTS`] measurements: no fit.
    TooFew {
        /// Number of measurements of the band.
        count: usize,
    },
    /// Fit done.
    Fitted(Box<BandFit>),
}

/// Result of a calibration run: one entry per band that has measurements.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Calibration {
    /// Outcomes, 2.4 GHz first.
    pub bands: Vec<(Band, BandOutcome)>,
}

impl Calibration {
    /// Fit of `band`, if one was done.
    pub fn fit(&self, band: Band) -> Option<&BandFit> {
        self.bands.iter().find_map(|(b, o)| match o {
            BandOutcome::Fitted(f) if *b == band => Some(f.as_ref()),
            _ => None,
        })
    }

    /// True when at least one band was fitted.
    pub fn has_fit(&self) -> bool {
        self.bands
            .iter()
            .any(|(_, o)| matches!(o, BandOutcome::Fitted(_)))
    }

    /// Writes the calibrated values of every fitted band into `project` (exponent in the
    /// settings, attenuations in the table). Other values are left as they are.
    pub fn apply(&self, project: &mut Project) -> Result<(), ValidationError> {
        for (band, outcome) in &self.bands {
            let BandOutcome::Fitted(fit) = outcome else {
                continue;
            };
            for (p, &v) in fit.params.iter().zip(&fit.after) {
                match p {
                    Param::Exponent => project.settings.path_loss_exponent.set(*band, v),
                    Param::Attenuation(m) => project.attenuation.set_db_per_cm(*m, *band, v)?,
                }
            }
        }
        project.settings.validate()
    }
}

/// Calibrates every band of `set` against `project`. Progress is reported in evaluations on
/// `ctl`; cancelling stops with [`SimError::Cancelled`].
pub fn calibrate(
    project: &Project,
    set: &MeasurementSet,
    ctl: &JobControl,
) -> Result<Calibration, SimError> {
    let bands: Vec<Band> = Band::ALL
        .into_iter()
        .filter(|&b| set.count(b) > 0)
        .collect();
    let fitted = bands
        .iter()
        .filter(|&&b| set.count(b) >= MIN_MEASUREMENTS)
        .count();
    ctl.set_total(fitted * MAX_EVALS);
    let mut out = Calibration::default();
    for band in bands {
        let index: Vec<usize> = (0..set.accepted.len())
            .filter(|&i| set.accepted[i].band == band)
            .collect();
        let outcome = if index.len() < MIN_MEASUREMENTS {
            BandOutcome::TooFew { count: index.len() }
        } else {
            let ms: Vec<Measurement> = index.iter().map(|&i| set.accepted[i].clone()).collect();
            let mut fit = fit_band(project, &ms, band, ctl)?;
            for p in &mut fit.points {
                p.measurement = index[p.measurement];
            }
            BandOutcome::Fitted(Box::new(fit))
        };
        out.bands.push((band, outcome));
    }
    Ok(out)
}

/// Fits one band; `PointFit::measurement` indexes `measurements`.
pub fn fit_band(
    project: &Project,
    measurements: &[Measurement],
    band: Band,
    ctl: &JobControl,
) -> Result<BandFit, SimError> {
    let seed = SEED ^ band.index() as u64;
    let (train, val) = split(measurements.len(), seed);
    let problem = Problem::new(project, measurements, band, train.clone())?;
    let before_pred = problem.predict(&problem.theta0, ctl)?;

    let mut rng = SplitMix64::new(seed.rotate_left(17));
    let mut starts = vec![problem.theta0.clone()];
    for _ in 1..STARTS {
        let mut x: Vec<f64> = problem
            .theta0
            .iter()
            .zip(problem.bounds.lo.iter().zip(&problem.bounds.hi))
            .map(|(t, (lo, hi))| t + (rng.next_f64() - 0.5) * PERTURBATION * (hi - lo))
            .collect();
        problem.bounds.project(&mut x);
        starts.push(x);
    }
    let per_start = MAX_EVALS / STARTS;
    let opts = Options {
        // A Nelder-Mead step can use up to n + 2 evaluations past the check.
        max_evals: per_start.saturating_sub(problem.params.len() + 2),
        ..Options::default()
    };
    let mut best: Option<Minimum> = None;
    let mut evals = 0;
    for x0 in &starts {
        let mut used = 0usize;
        let m = minimize(
            |x| {
                used += 1;
                ctl.tick();
                problem.objective(x, ctl)
            },
            x0,
            &problem.bounds,
            &opts,
        )?;
        for _ in used..per_start {
            ctl.tick();
        }
        evals += m.evals;
        // Strictly better only: ties keep the earlier start (the project values first).
        if best.as_ref().is_none_or(|b| m.f < b.f) {
            best = Some(m);
        }
    }
    let after = best.map_or_else(|| problem.theta0.clone(), |m| m.x);
    let after_pred = problem.predict(&after, ctl)?;

    let residuals = |pred: &[f64]| -> Vec<f64> {
        pred.iter()
            .zip(measurements)
            .map(|(p, m)| p - m.dbm)
            .collect()
    };
    let report = Report {
        before: SplitStats::of(&residuals(&before_pred), &train, &val),
        after: SplitStats::of(&residuals(&after_pred), &train, &val),
    };
    let points = (0..measurements.len())
        .map(|i| PointFit {
            measurement: i,
            training: train.binary_search(&i).is_ok(),
            before_dbm: before_pred[i],
            after_dbm: after_pred[i],
        })
        .collect();
    Ok(BandFit {
        bounds: problem
            .bounds
            .lo
            .iter()
            .copied()
            .zip(problem.bounds.hi.iter().copied())
            .collect(),
        params: problem.params.clone(),
        before: problem.theta0.clone(),
        after,
        report,
        points,
        evals,
    })
}
