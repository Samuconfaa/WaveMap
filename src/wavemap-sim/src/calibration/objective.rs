//! Calibration objective of one band: predicted minus measured power at the measurement points.
//!
//! The scene of each floor is compiled once; an evaluation only changes the tables of the
//! request (`Scene` does not depend on them, see `docs/architecture.md` D3) and computes the
//! best-server power at the points, never the full grid.
//!
//! Objective: `RMSE(training) + λ/N · Σ ((θ − θ0) / σ)²` with `σ_n = 0.5`,
//! `σ_a = 50 % · θ0`, `λ = 1`, `N` = training measurements.

use glam::DVec2;
use wavemap_core::measurements::Measurement;
use wavemap_core::model::{FloorId, Project};
use wavemap_core::{AttenuationTable, Band, Material};

use super::nelder_mead::Bounds;
use crate::job::JobControl;
use crate::model_trait::{SimError, SimRequest};
use crate::ray_tracing::RayTracing2D;
use crate::scene::Scene;
use crate::walls::crossing_cos;

/// Weight of the regularisation term.
pub const LAMBDA: f64 = 1.0;
/// Prior spread of the path-loss exponent.
pub const SIGMA_EXPONENT: f64 = 0.5;
/// Prior spread of an attenuation, as a fraction of its starting value.
pub const SIGMA_ATTENUATION_FRACTION: f64 = 0.5;
/// Smallest prior spread of an attenuation (dB/cm), for a starting value of 0.
pub const MIN_SIGMA_ATTENUATION: f64 = 0.05;
/// Box of the path-loss exponent (same range as the settings).
pub const EXPONENT_BOUNDS: (f64, f64) = (1.5, 4.0);
/// Box of an attenuation, as factors of the starting value.
pub const ATTENUATION_FACTORS: (f64, f64) = (0.1, 5.0);
/// Smallest upper bound of an attenuation (dB/cm), for a starting value near 0.
pub const MIN_ATTENUATION_HI: f64 = 0.5;
/// Largest attenuation accepted by the table (dB/cm).
pub const MAX_ATTENUATION: f64 = 100.0;
/// Predictions are floored here: a receiver cannot report less, and an unreachable point would
/// otherwise weigh hundreds of dB in the error.
pub const PREDICTION_FLOOR_DBM: f64 = -110.0;

/// A fitted parameter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Param {
    /// Path-loss exponent of the band.
    Exponent,
    /// Attenuation (dB/cm) of a material at the band.
    Attenuation(Material),
}

impl Param {
    /// i18n key of the parameter name.
    pub fn i18n_key(self) -> &'static str {
        match self {
            Param::Exponent => "calib.param.exponent",
            Param::Attenuation(m) => m.i18n_key(),
        }
    }
}

/// Measurements of one floor with their compiled scene and request.
struct Group {
    scene: Scene,
    request: SimRequest,
    points: Vec<DVec2>,
    /// Position of each point in the measurement list of the problem.
    index: Vec<usize>,
}

/// Everything needed to evaluate the objective of one band.
pub struct Problem {
    band: Band,
    groups: Vec<Group>,
    measured: Vec<f64>,
    train: Vec<usize>,
    /// Parameters being fitted, exponent first, then materials in table order.
    pub params: Vec<Param>,
    /// Starting values (the project values).
    pub theta0: Vec<f64>,
    /// Box of each parameter.
    pub bounds: Bounds,
    sigma: Vec<f64>,
    attenuation: AttenuationTable,
}

impl Problem {
    /// Builds the problem for `measurements` (all of `band`); `train` lists the indices used by
    /// the fit. Only the materials crossed by a direct path from a router to a training point
    /// are fitted; the others keep their value.
    pub fn new(
        project: &Project,
        measurements: &[Measurement],
        band: Band,
        train: Vec<usize>,
    ) -> Result<Self, SimError> {
        if project.routers.is_empty() {
            return Err(SimError::NoRouters);
        }
        let mut floors: Vec<FloorId> = measurements.iter().map(|m| m.floor).collect();
        floors.sort_unstable_by_key(|f| f.0);
        floors.dedup();
        let mut groups = Vec::with_capacity(floors.len());
        for id in floors {
            let floor = project.floor(id).ok_or(SimError::FloorNotFound)?;
            let index: Vec<usize> = (0..measurements.len())
                .filter(|&i| measurements[i].floor == id)
                .collect();
            groups.push(Group {
                scene: Scene::compile(floor),
                request: SimRequest::from_project(project, id, band)?,
                points: index.iter().map(|&i| measurements[i].position).collect(),
                index,
            });
        }
        let crossed = crossed_materials(&groups, &train);
        let mut params = vec![Param::Exponent];
        params.extend(
            Material::ALL
                .into_iter()
                .filter(|m| crossed.contains(m))
                .map(Param::Attenuation),
        );
        let n0 = project.settings.path_loss_exponent.get(band);
        let theta0: Vec<f64> = params
            .iter()
            .map(|p| match p {
                Param::Exponent => n0,
                Param::Attenuation(m) => project.attenuation.get_db_per_cm(*m, band),
            })
            .collect();
        let (lo, hi): (Vec<f64>, Vec<f64>) = params
            .iter()
            .zip(&theta0)
            .map(|(p, &v)| bounds_of(*p, v))
            .unzip();
        let sigma = params
            .iter()
            .zip(&theta0)
            .map(|(p, &v)| match p {
                Param::Exponent => SIGMA_EXPONENT,
                Param::Attenuation(_) => {
                    (SIGMA_ATTENUATION_FRACTION * v).max(MIN_SIGMA_ATTENUATION)
                }
            })
            .collect();
        Ok(Self {
            band,
            groups,
            measured: measurements.iter().map(|m| m.dbm).collect(),
            train,
            params,
            theta0,
            bounds: Bounds { lo, hi },
            sigma,
            attenuation: project.attenuation.clone(),
        })
    }

    /// Band of the problem.
    pub fn band(&self) -> Band {
        self.band
    }

    /// Predicted power (dBm) at every measurement with the parameters `theta`.
    pub fn predict(&self, theta: &[f64], ctl: &JobControl) -> Result<Vec<f64>, SimError> {
        let (exponent, attenuation) = self.tables(theta)?;
        let mut out = vec![PREDICTION_FLOOR_DBM; self.measured.len()];
        for g in &self.groups {
            if ctl.is_cancelled() {
                return Err(SimError::Cancelled);
            }
            let mut req = g.request.clone();
            req.settings.path_loss_exponent.set(self.band, exponent);
            req.attenuation = attenuation.clone();
            let powers = RayTracing2D.best_power_at(&g.scene, &req, &g.points);
            for (&i, p) in g.index.iter().zip(powers) {
                out[i] = p.max(PREDICTION_FLOOR_DBM);
            }
        }
        Ok(out)
    }

    /// `predicted − measured` (dB) for every measurement.
    pub fn residuals(&self, theta: &[f64], ctl: &JobControl) -> Result<Vec<f64>, SimError> {
        Ok(self
            .predict(theta, ctl)?
            .iter()
            .zip(&self.measured)
            .map(|(p, m)| p - m)
            .collect())
    }

    /// Value of the objective at `theta`.
    pub fn objective(&self, theta: &[f64], ctl: &JobControl) -> Result<f64, SimError> {
        let r = self.residuals(theta, ctl)?;
        let n = self.train.len().max(1) as f64;
        let rmse = (self.train.iter().map(|&i| r[i] * r[i]).sum::<f64>() / n).sqrt();
        let prior: f64 = theta
            .iter()
            .zip(&self.theta0)
            .zip(&self.sigma)
            .map(|((t, t0), s)| ((t - t0) / s).powi(2))
            .sum();
        Ok(rmse + LAMBDA / n * prior)
    }

    /// Path-loss exponent and attenuation table described by `theta`.
    pub fn tables(&self, theta: &[f64]) -> Result<(f64, AttenuationTable), SimError> {
        let mut exponent = 0.0;
        let mut table = self.attenuation.clone();
        for (p, &v) in self.params.iter().zip(theta) {
            match p {
                Param::Exponent => exponent = v,
                Param::Attenuation(m) => table.set_db_per_cm(*m, self.band, v)?,
            }
        }
        Ok((exponent, table))
    }
}

/// Box of a parameter starting at `v`.
pub fn bounds_of(p: Param, v: f64) -> (f64, f64) {
    match p {
        Param::Exponent => EXPONENT_BOUNDS,
        Param::Attenuation(_) => (
            ATTENUATION_FACTORS.0 * v,
            (ATTENUATION_FACTORS.1 * v).clamp(MIN_ATTENUATION_HI, MAX_ATTENUATION),
        ),
    }
}

/// Materials crossed by the straight path from some router to some training point.
fn crossed_materials(groups: &[Group], train: &[usize]) -> Vec<Material> {
    let mut found = Vec::new();
    let mut cand = Vec::new();
    for g in groups {
        for (k, &i) in g.index.iter().enumerate() {
            if train.binary_search(&i).is_err() {
                continue;
            }
            let rx = g.points[k];
            for r in &g.request.routers {
                g.scene.candidates(r.position, rx, &mut cand);
                for &s in &cand {
                    let seg = &g.scene.segments()[s as usize];
                    if !found.contains(&seg.material) && crossing_cos(seg, r.position, rx).is_some()
                    {
                        found.push(seg.material);
                    }
                }
            }
        }
    }
    found
}
