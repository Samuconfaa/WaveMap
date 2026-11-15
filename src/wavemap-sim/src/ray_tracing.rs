//! `RayTracing2D`, the default propagation model.
//!
//! it-06 implements only the direct path (no reflections, no diffraction):
//! `P_rx = P_tx + G_tx + g(θ) − PL(d3D) + G_rx − Σ L_walls − L_slabs`.
//! Reflections (it-07) and diffraction (it-08) add rays to the same per-router sum.

use glam::DVec2;

use crate::antenna::pattern_gain_db;
use crate::combine::{NO_SIGNAL_DBM, best_server};
use crate::interfloor::distance_3d_m;
use crate::job::{JobControl, fill_rows};
use crate::model_trait::{FloorResult, NO_ROUTER, PropagationModel, SimError, SimRequest};
use crate::pathloss::path_loss_db;
use crate::scene::Scene;
use crate::walls::wall_loss_db;

/// Largest result grid accepted (cells). About 25 M cells is 125 MB of results.
pub const MAX_RESULT_CELLS: u64 = 25_000_000;

/// 2D ray-tracing model (direct path only in it-06).
#[derive(Debug, Clone, Copy, Default)]
pub struct RayTracing2D;

impl RayTracing2D {
    fn direct_ray_dbm(scene: &Scene, req: &SimRequest, router: usize, rx: DVec2) -> f64 {
        let Some(r) = req.routers.get(router) else {
            return NO_SIGNAL_DBM;
        };
        let s = &req.settings;
        let rx_z = req.target_elevation_m + s.receiver_height_m;
        let horizontal = r.position.distance(rx);
        let d3 = distance_3d_m(horizontal, rx_z - r.z_m);
        let pl = path_loss_db(
            d3,
            req.band.default_frequency_ghz(),
            s.path_loss_exponent.get(req.band),
        );
        let walls = wall_loss_db(scene, r.position, rx, |m| {
            req.attenuation.get_db_per_cm(m, req.band)
        });
        let pattern = pattern_gain_db(&r.pattern, r.rotation_deg, rx - r.position);
        r.tx_power_dbm + r.antenna_gain_dbi + pattern + s.receiver_gain_dbi
            - pl
            - walls
            - r.slab_loss_db
    }

    fn best_at(scene: &Scene, req: &SimRequest, rx: DVec2) -> Option<(usize, f64)> {
        best_server((0..req.routers.len()).map(|i| Self::direct_ray_dbm(scene, req, i, rx)))
    }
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
        let (power_dbm, best_router) = fill_rows(cols, rows, ctl, |row, power, best| {
            let y = origin.y + (row as f64 + 0.5) * cell;
            for (col, (p, b)) in power.iter_mut().zip(best.iter_mut()).enumerate() {
                let rx = DVec2::new(origin.x + (col as f64 + 0.5) * cell, y);
                match Self::best_at(scene, req, rx) {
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
        Self::direct_ray_dbm(scene, req, router, rx)
    }
}
