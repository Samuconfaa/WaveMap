//! `RayTracing2D`, the default propagation model.
//!
//! Each ray (direct, reflected, diffracted) has the power
//! `P = P_tx + G_tx + g(θ) − PL(d3D) + G_rx − Σ L_reflections − Σ L_diffractions − Σ L_walls
//! − L_slabs`, where `d3D` is the full path length and `θ` the departure direction of the first
//! leg. The rays of one router are summed incoherently in mW (direct, then reflections, then
//! diffractions); the best router wins the cell.

use std::time::Instant;

use glam::DVec2;
use rayon::prelude::*;

use crate::antenna::pattern_gain_db;
use crate::combine::{MIN_RAY_DBM, NO_SIGNAL_DBM, best_server, combine_rays};
use crate::degrade::{ProbeCost, grid_size};
use crate::diffraction::{ChainSet, DiffractionGraph, LegCache, Search, wavenumber};
use crate::interfloor::distance_3d_m;
use crate::job::{JobControl, fill_rows};
use crate::model_trait::{
    FloorResult, NO_ROUTER, PropagationModel, RouterSnapshot, SimError, SimRequest,
};
use crate::pathloss::path_loss_db;
use crate::reflections::{ImageSet, Path};
use crate::scene::Scene;
use crate::walls::wall_loss_db;

/// Largest result grid accepted (cells). About 25 M cells is 125 MB of results.
pub const MAX_RESULT_CELLS: u64 = 25_000_000;

/// 2D ray-tracing model (direct path and reflections).
#[derive(Debug, Clone, Copy, Default)]
pub struct RayTracing2D;

impl RayTracing2D {
    /// Power of one ray that travels `length_m` in the plane along `legs`, leaving the router in
    /// the direction `first_dir`, with `extra_loss_db` of reflection or diffraction losses.
    /// `walls_db` is the wall loss when already known; otherwise it is computed leg by leg.
    fn ray_dbm(
        scene: &Scene,
        req: &SimRequest,
        r: &RouterSnapshot,
        legs: impl Iterator<Item = (DVec2, DVec2)>,
        extra_loss_db: f64,
        walls_db: Option<f64>,
    ) -> f64 {
        let s = &req.settings;
        let rx_z = req.target_elevation_m + s.receiver_height_m;
        let mut horizontal = 0.0;
        let mut walls = 0.0;
        let mut first_dir = None;
        for (a, b) in legs {
            horizontal += a.distance(b);
            if walls_db.is_none() {
                walls += wall_loss_db(scene, a, b, |m| req.attenuation.get_db_per_cm(m, req.band));
            }
            first_dir.get_or_insert(b - a);
        }
        let walls = walls_db.unwrap_or(walls);
        let d3 = distance_3d_m(horizontal, rx_z - r.z_m);
        let pl = path_loss_db(
            d3,
            req.band.default_frequency_ghz(),
            s.path_loss_exponent.get(req.band),
        );
        let pattern = pattern_gain_db(&r.pattern, r.rotation_deg, first_dir.unwrap_or(DVec2::X));
        r.tx_power_dbm + r.antenna_gain_dbi + pattern + s.receiver_gain_dbi
            - pl
            - walls
            - extra_loss_db
            - r.slab_loss_db
    }

    /// Largest power (dBm) a ray of this router can have at path length `len_m` after losing
    /// `loss_db` to walls and diffraction. Used to prune diffraction chains early.
    fn ray_ceiling_dbm(req: &SimRequest, r: &RouterSnapshot, len_m: f64, loss_db: f64) -> f64 {
        let s = &req.settings;
        let rx_z = req.target_elevation_m + s.receiver_height_m;
        let pl = path_loss_db(
            distance_3d_m(len_m, rx_z - r.z_m),
            req.band.default_frequency_ghz(),
            s.path_loss_exponent.get(req.band),
        );
        r.tx_power_dbm + r.antenna_gain_dbi + s.receiver_gain_dbi - pl - loss_db - r.slab_loss_db
    }

    /// Calls `f` with the diffraction search of router `r`.
    fn with_search<T>(
        scene: &Scene,
        req: &SimRequest,
        r: &RouterSnapshot,
        k: f64,
        f: impl FnOnce(&Search) -> T,
    ) -> T {
        let wall = |a: DVec2, b: DVec2| {
            wall_loss_db(scene, a, b, |m| req.attenuation.get_db_per_cm(m, req.band))
        };
        let too_weak = |len: f64, loss: f64| Self::ray_ceiling_dbm(req, r, len, loss) < MIN_RAY_DBM;
        let search = Search {
            max_order: req.settings.max_diffraction_order,
            k,
            wall_loss_db: &wall,
            too_weak: &too_weak,
        };
        f(&search)
    }

    /// Powers (dBm) of the direct, reflected and diffracted rays of one router at `rx`, before
    /// the threshold and the cap, written to `scratch.rays`. Order: direct, order 1 then
    /// order 2 reflections (each by index), then diffractions in chain order. Diffraction
    /// chains that cannot reach [`MIN_RAY_DBM`] are not listed.
    fn router_rays_dbm(
        scene: &Scene,
        req: &SimRequest,
        router: usize,
        prep: &Prepared,
        rx: DVec2,
        scratch: &mut Scratch,
    ) {
        scratch.rays.clear();
        scratch.paths.clear();
        let Some(r) = req.routers.get(router) else {
            return;
        };
        scratch.rays.push(Self::ray_dbm(
            scene,
            req,
            r,
            std::iter::once((r.position, rx)),
            0.0,
            None,
        ));
        prep.images[router].paths_to(scene, rx, |m| req.reflection.get_db(m), &mut scratch.paths);
        Self::with_search(scene, req, r, prep.k, |search| {
            prep.chains[router].paths_to(scene, rx, search, &mut scratch.legs, &mut scratch.paths);
        });
        let Scratch { rays, paths, .. } = scratch;
        rays.extend(
            paths
                .iter()
                .map(|p| Self::ray_dbm(scene, req, r, p.legs(), p.extra_loss_db, p.walls_db)),
        );
    }

    /// Incoherent sum (dBm) of the rays of one router at `rx` (see [`combine_rays`]).
    fn router_power_dbm(
        scene: &Scene,
        req: &SimRequest,
        router: usize,
        prep: &Prepared,
        rx: DVec2,
        scratch: &mut Scratch,
    ) -> f64 {
        if router >= req.routers.len() {
            return NO_SIGNAL_DBM;
        }
        Self::router_rays_dbm(scene, req, router, prep, rx, scratch);
        combine_rays(&scratch.rays)
    }

    /// Powers (dBm) of every ray of router `router` at `rx`, before the −110 dBm threshold and
    /// the 64-ray cap, in summing order. Empty for an unknown router. For tests and
    /// diagnostics; [`PropagationModel::received_power_dbm`] combines them.
    pub fn rays_dbm(&self, scene: &Scene, req: &SimRequest, router: usize, rx: DVec2) -> Vec<f64> {
        let prep = Self::prepare(scene, req);
        let mut scratch = Scratch::default();
        Self::router_rays_dbm(scene, req, router, &prep, rx, &mut scratch);
        scratch.rays
    }

    /// Best-server power (dBm, [`NO_SIGNAL_DBM`] where no router serves) of router set `req`
    /// at every point of `points`, preparing the receiver-independent data once. Faster than
    /// [`PropagationModel::received_power_dbm`] point by point (calibration, probes).
    pub fn best_power_at(&self, scene: &Scene, req: &SimRequest, points: &[DVec2]) -> Vec<f64> {
        let prep = Self::prepare(scene, req);
        let mut scratch = Scratch::default();
        points
            .iter()
            .map(|&rx| {
                Self::best_at(scene, req, &prep, rx, &mut scratch).map_or(NO_SIGNAL_DBM, |b| b.1)
            })
            .collect()
    }

    fn prepare(scene: &Scene, req: &SimRequest) -> Prepared {
        let k = wavenumber(req.band.default_frequency_ghz());
        let graph = DiffractionGraph::build(scene);
        let chains = req
            .routers
            .iter()
            .map(|r| Self::with_search(scene, req, r, k, |s| graph.chains(scene, r.position, s)))
            .collect();
        Prepared {
            images: req
                .routers
                .iter()
                .map(|r| ImageSet::build(scene, r.position, req.settings.max_reflection_order))
                .collect(),
            chains,
            k,
        }
    }

    fn best_at(
        scene: &Scene,
        req: &SimRequest,
        prep: &Prepared,
        rx: DVec2,
        scratch: &mut Scratch,
    ) -> Option<(usize, f64)> {
        let mut powers = std::mem::take(&mut scratch.best);
        powers.clear();
        powers.extend(
            (0..req.routers.len())
                .map(|i| Self::router_power_dbm(scene, req, i, prep, rx, scratch)),
        );
        let best = best_server(powers.iter().copied());
        scratch.best = powers;
        best
    }
}

/// Data that depends on the scene and the routers but not on the receiver.
struct Prepared {
    images: Vec<ImageSet>,
    /// Diffraction chains of each router.
    chains: Vec<ChainSet>,
    k: f64,
}

/// Buffers reused from one cell to the next (one per row, so no sharing between threads).
#[derive(Default)]
struct Scratch {
    paths: Vec<Path>,
    rays: Vec<f64>,
    best: Vec<f64>,
    legs: LegCache,
}

impl PropagationModel for RayTracing2D {
    fn simulate_floor(
        &self,
        scene: &Scene,
        req: &SimRequest,
        ctl: &JobControl,
    ) -> Result<FloorResult, SimError> {
        if req.routers.is_empty() {
            return Err(SimError::NoRouters);
        }
        if scene.is_empty() {
            return Err(SimError::EmptyFloor);
        }
        let cell = req.settings.grid_m;
        let (cols, rows) = grid_size(scene, cell);
        let cells = cols as u64 * rows as u64;
        if cells > MAX_RESULT_CELLS {
            return Err(SimError::GridTooLarge { cells });
        }
        let origin = scene.min();
        let prep = Self::prepare(scene, req);
        let (power_dbm, best_router) = fill_rows(cols, rows, ctl, |row, power, best| {
            let y = origin.y + (row as f64 + 0.5) * cell;
            let mut scratch = Scratch::default();
            for (col, (p, b)) in power.iter_mut().zip(best.iter_mut()).enumerate() {
                let rx = DVec2::new(origin.x + (col as f64 + 0.5) * cell, y);
                match Self::best_at(scene, req, &prep, rx, &mut scratch) {
                    Some((i, dbm)) => {
                        *p = dbm as f32;
                        *b = u16::try_from(i).unwrap_or(NO_ROUTER);
                    }
                    None => {
                        *p = NO_SIGNAL_DBM as f32;
                        *b = NO_ROUTER;
                    }
                }
            }
        })?;
        Ok(FloorResult {
            floor: req.target_floor,
            band: req.band,
            origin,
            cell_m: cell,
            cols,
            rows,
            power_dbm,
            best_router,
        })
    }

    fn received_power_dbm(&self, scene: &Scene, req: &SimRequest, router: usize, rx: DVec2) -> f64 {
        if router >= req.routers.len() {
            return NO_SIGNAL_DBM;
        }
        let prep = Self::prepare(scene, req);
        Self::router_power_dbm(scene, req, router, &prep, rx, &mut Scratch::default())
    }

    fn probe_cost(&self, scene: &Scene, req: &SimRequest, points: &[DVec2]) -> ProbeCost {
        let t0 = Instant::now();
        let prep = Self::prepare(scene, req);
        let t1 = Instant::now();
        // Same work as a grid cell; the values are not needed.
        let _sum: f64 = points
            .par_iter()
            .map_init(Scratch::default, |scratch, &rx| {
                Self::best_at(scene, req, &prep, rx, scratch).map_or(0.0, |(_, p)| p)
            })
            .sum();
        ProbeCost {
            prepare_s: t1.duration_since(t0).as_secs_f64(),
            points_s: t1.elapsed().as_secs_f64(),
            points: points.len(),
        }
    }
}
