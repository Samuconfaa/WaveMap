//! `RayTracing2D`, the default propagation model.
//!
//! Each ray (direct, reflected, diffracted) has the power
//! `P = P_tx + G_tx + g(θ) − PL(d3D) + G_rx − Σ L_reflections − Σ L_diffractions − Σ L_walls
//! − L_slabs`, where `d3D` is the full path length and `θ` the departure direction of the first
//! leg. The rays of one router are summed incoherently in mW (direct, then reflections, then
//! diffractions); the best router wins the cell.

use glam::DVec2;

use crate::antenna::pattern_gain_db;
use crate::combine::{MIN_RAY_DBM, NO_SIGNAL_DBM, best_server, combine_rays};
use crate::diffraction::{DiffractionGraph, Search, wavenumber};
use crate::interfloor::distance_3d_m;
use crate::job::{JobControl, fill_rows};
use crate::model_trait::{
    FloorResult, NO_ROUTER, PropagationModel, RouterSnapshot, SimError, SimRequest,
};
use crate::pathloss::path_loss_db;
use crate::reflections::ImageSet;
use crate::scene::Scene;
use crate::walls::wall_loss_db;

/// Largest result grid accepted (cells). About 25 M cells is 125 MB of results.
pub const MAX_RESULT_CELLS: u64 = 25_000_000;

/// 2D ray-tracing model (direct path and reflections).
#[derive(Debug, Clone, Copy, Default)]
pub struct RayTracing2D;

impl RayTracing2D {
    /// Power of one ray that travels `length_m` in the plane along `legs`, leaving the router in
    /// the direction `first_dir`, with `extra_loss_db` of reflection losses.
    fn ray_dbm(
        scene: &Scene,
        req: &SimRequest,
        r: &RouterSnapshot,
        legs: impl Iterator<Item = (DVec2, DVec2)>,
        extra_loss_db: f64,
    ) -> f64 {
        let s = &req.settings;
        let rx_z = req.target_elevation_m + s.receiver_height_m;
        let mut horizontal = 0.0;
        let mut walls = 0.0;
        let mut first_dir = None;
        for (a, b) in legs {
            horizontal += a.distance(b);
            walls += wall_loss_db(scene, a, b, |m| req.attenuation.get_db_per_cm(m, req.band));
            first_dir.get_or_insert(b - a);
        }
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

    /// Powers (dBm) of the direct, reflected and diffracted rays of one router at `rx`, before
    /// the threshold and the cap. Order: direct, order 1 then order 2 reflections (each by
    /// index), then diffractions in search order. Diffraction chains that cannot reach
    /// [`MIN_RAY_DBM`] are not listed.
    fn router_rays_dbm(
        scene: &Scene,
        req: &SimRequest,
        router: usize,
        prep: &Prepared,
        rx: DVec2,
    ) -> Vec<f64> {
        let Some(r) = req.routers.get(router) else {
            return Vec::new();
        };
        let mut rays = vec![Self::ray_dbm(
            scene,
            req,
            r,
            std::iter::once((r.position, rx)),
            0.0,
        )];
        let mut paths = Vec::new();
        prep.images[router].paths_to(scene, rx, |m| req.reflection.get_db(m), &mut paths);
        let wall = |a: DVec2, b: DVec2| {
            wall_loss_db(scene, a, b, |m| req.attenuation.get_db_per_cm(m, req.band))
        };
        let too_weak = |len: f64, loss: f64| Self::ray_ceiling_dbm(req, r, len, loss) < MIN_RAY_DBM;
        let search = Search {
            max_order: req.settings.max_diffraction_order,
            k: prep.k,
            wall_loss_db: &wall,
            too_weak: &too_weak,
        };
        prep.graph
            .paths_to(scene, r.position, rx, &search, &mut paths);
        rays.extend(
            paths
                .iter()
                .map(|p| Self::ray_dbm(scene, req, r, p.legs(), p.extra_loss_db)),
        );
        rays
    }

    /// Incoherent sum (dBm) of the rays of one router at `rx` (see [`combine_rays`]).
    fn router_power_dbm(
        scene: &Scene,
        req: &SimRequest,
        router: usize,
        prep: &Prepared,
        rx: DVec2,
    ) -> f64 {
        if router >= req.routers.len() {
            return NO_SIGNAL_DBM;
        }
        combine_rays(&Self::router_rays_dbm(scene, req, router, prep, rx))
    }

    /// Powers (dBm) of every ray of router `router` at `rx`, before the −110 dBm threshold and
    /// the 64-ray cap, in summing order. Empty for an unknown router. For tests and
    /// diagnostics; [`PropagationModel::received_power_dbm`] combines them.
    pub fn rays_dbm(&self, scene: &Scene, req: &SimRequest, router: usize, rx: DVec2) -> Vec<f64> {
        let prep = Self::prepare(scene, req);
        Self::router_rays_dbm(scene, req, router, &prep, rx)
    }

    fn prepare(scene: &Scene, req: &SimRequest) -> Prepared {
        Prepared {
            images: req
                .routers
                .iter()
                .map(|r| ImageSet::build(scene, r.position, req.settings.max_reflection_order))
                .collect(),
            graph: DiffractionGraph::build(scene),
            k: wavenumber(req.band.default_frequency_ghz()),
        }
    }

    fn best_at(
        scene: &Scene,
        req: &SimRequest,
        prep: &Prepared,
        rx: DVec2,
    ) -> Option<(usize, f64)> {
        best_server((0..req.routers.len()).map(|i| Self::router_power_dbm(scene, req, i, prep, rx)))
    }
}

/// Data that depends on the scene and the routers but not on the receiver.
struct Prepared {
    images: Vec<ImageSet>,
    graph: DiffractionGraph,
    k: f64,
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
        let ext = scene.max() - scene.min();
        let cols = (ext.x / cell).ceil().max(1.0) as usize;
        let rows = (ext.y / cell).ceil().max(1.0) as usize;
        let cells = cols as u64 * rows as u64;
        if cells > MAX_RESULT_CELLS {
            return Err(SimError::GridTooLarge { cells });
        }
        let origin = scene.min();
        let prep = Self::prepare(scene, req);
        let (power_dbm, best_router) = fill_rows(cols, rows, ctl, |row, power, best| {
            let y = origin.y + (row as f64 + 0.5) * cell;
            for (col, (p, b)) in power.iter_mut().zip(best.iter_mut()).enumerate() {
                let rx = DVec2::new(origin.x + (col as f64 + 0.5) * cell, y);
                match Self::best_at(scene, req, &prep, rx) {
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
        Self::router_power_dbm(scene, req, router, &prep, rx)
    }
}
