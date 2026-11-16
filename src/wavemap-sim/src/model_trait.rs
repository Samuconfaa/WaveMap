//! The propagation-model interface and the data that crosses it.
//!
//! A simulation works on immutable data only: a [`Scene`] (geometry) and a [`SimRequest`]
//! (snapshot of routers, tables and settings). Results go to a separate [`FloorResult`], so a
//! cancelled run can never leave the project half-modified.

use glam::DVec2;
use wavemap_core::error::ValidationError;
use wavemap_core::model::{AntennaPattern, FloorId, Project, RouterId, WifiStandard};
use wavemap_core::{AttenuationTable, Band, ReflectionTable, SimSettings, SlabTable};

use crate::degrade::ProbeCost;
use crate::interfloor::{FloorLevel, slab_loss_db};
use crate::job::JobControl;
use crate::scene::Scene;

/// Value of [`FloorResult::best_router`] where no router serves the cell.
pub const NO_ROUTER: u16 = u16::MAX;

/// Why a simulation did not produce a result.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum SimError {
    /// The user cancelled the job.
    #[error("simulation cancelled")]
    Cancelled,
    /// No router in the project.
    #[error("no router to simulate")]
    NoRouters,
    /// The floor to simulate has no walls (nothing defines the area).
    #[error("the floor has no walls")]
    EmptyFloor,
    /// The floor id is not in the project.
    #[error("floor not found")]
    FloorNotFound,
    /// The result grid would be too large.
    #[error("result grid too large ({cells} cells)")]
    GridTooLarge {
        /// Requested number of cells.
        cells: u64,
    },
    /// Invalid settings or tables.
    #[error("invalid parameters: {0}")]
    Invalid(#[from] ValidationError),
    /// The worker thread ended without a result (it panicked).
    #[error("simulation worker stopped unexpectedly")]
    WorkerLost,
    /// The run was stopped because it would exceed its time budget. Budgeted runs restart at
    /// a lower quality level (see [`crate::degrade`]); the user only sees it if no lower level
    /// exists.
    #[error("simulation stopped: over the time budget")]
    OverBudget,
}

impl SimError {
    /// i18n key of the user-facing message.
    pub fn i18n_key(&self) -> &'static str {
        match self {
            SimError::Cancelled => "sim.err.cancelled",
            SimError::NoRouters => "sim.err.no_routers",
            SimError::EmptyFloor => "sim.err.empty_floor",
            SimError::FloorNotFound => "sim.err.floor_not_found",
            SimError::GridTooLarge { .. } => "sim.err.grid_too_large",
            SimError::Invalid(_) => "sim.err.invalid",
            SimError::WorkerLost => "sim.err.worker_lost",
            SimError::OverBudget => "sim.err.over_budget",
        }
    }
}

/// Router data frozen for a simulation.
#[derive(Debug, Clone, PartialEq)]
pub struct RouterSnapshot {
    /// Router id in the project.
    pub id: RouterId,
    /// Floor the router stands on.
    pub floor: FloorId,
    /// Position on its floor plan (m); also its projection on the target floor.
    pub position: DVec2,
    /// Elevation of the router: floor level plus mounting height (m).
    pub z_m: f64,
    /// Orientation of the main lobe (degrees, counter-clockwise from +X).
    pub rotation_deg: f64,
    /// Transmit power for the simulated band (dBm).
    pub tx_power_dbm: f64,
    /// Peak antenna gain for the simulated band (dBi).
    pub antenna_gain_dbi: f64,
    /// Horizontal pattern.
    pub pattern: AntennaPattern,
    /// Total loss of the slabs between this router and the target floor (dB).
    pub slab_loss_db: f64,
    /// Wi-Fi standard (for the throughput estimate only).
    pub standard: WifiStandard,
    /// Number of antennas (for the throughput estimate only).
    pub antennas: u8,
    /// Configured channel width for the simulated band (for the throughput estimate only).
    pub channel_width_mhz: u16,
}

/// Everything a model needs besides the geometry. Fields are public so tests and calibration
/// can change one table entry and run again without recompiling the scene.
#[derive(Debug, Clone, PartialEq)]
pub struct SimRequest {
    /// Simulated band.
    pub band: Band,
    /// Floor being simulated.
    pub target_floor: FloorId,
    /// Elevation of the target floor level (m).
    pub target_elevation_m: f64,
    /// Routers of every floor, in project order (the order defines the result indices).
    pub routers: Vec<RouterSnapshot>,
    /// Floors of the building, for slab losses.
    pub levels: Vec<FloorLevel>,
    /// Simulation settings.
    pub settings: SimSettings,
    /// Wall attenuation table.
    pub attenuation: AttenuationTable,
    /// Reflection table (used from it-07).
    pub reflection: ReflectionTable,
    /// Slab loss table.
    pub slab: SlabTable,
}

impl SimRequest {
    /// Snapshots `prj` for a simulation of `floor` at `band`. Validates settings and tables.
    pub fn from_project(prj: &Project, floor: FloorId, band: Band) -> Result<Self, SimError> {
        let target = prj.floor(floor).ok_or(SimError::FloorNotFound)?;
        prj.settings.validate()?;
        prj.attenuation.validate()?;
        prj.reflection.validate()?;
        prj.slab.validate()?;
        let levels: Vec<FloorLevel> = prj
            .floors
            .iter()
            .map(|f| FloorLevel {
                id: f.id,
                elevation_m: f.elevation_m,
                slab: f.slab_material,
            })
            .collect();
        let routers = prj
            .routers
            .iter()
            .filter_map(|r| {
                let rf = prj.floor(r.floor)?;
                Some(RouterSnapshot {
                    id: r.id,
                    floor: r.floor,
                    position: r.position,
                    z_m: rf.elevation_m + r.height_m,
                    rotation_deg: r.rotation_deg,
                    tx_power_dbm: r.spec.tx_power_dbm.get(band),
                    antenna_gain_dbi: r.spec.antenna_gain_dbi.get(band),
                    pattern: r.spec.pattern,
                    slab_loss_db: slab_loss_db(&levels, r.floor, floor, |m| {
                        prj.slab.get_db(m, band)
                    }),
                    standard: r.spec.standard,
                    antennas: r.spec.antennas,
                    channel_width_mhz: r.spec.channel_width_mhz.get(band),
                })
            })
            .collect();
        Ok(Self {
            band,
            target_floor: floor,
            target_elevation_m: target.elevation_m,
            routers,
            levels,
            settings: prj.settings.clone(),
            attenuation: prj.attenuation.clone(),
            reflection: prj.reflection.clone(),
            slab: prj.slab.clone(),
        })
    }

    /// Throughput link of each router, indexed like [`SimRequest::routers`].
    pub fn links(&self) -> Vec<crate::throughput::Link> {
        self.routers
            .iter()
            .map(|r| crate::throughput::Link::of(r, self.band))
            .collect()
    }
}

/// Result grid of one floor and one band. Row 0 is the lowest `y` (model Y points up).
#[derive(Debug, Clone, PartialEq)]
pub struct FloorResult {
    /// Floor simulated.
    pub floor: FloorId,
    /// Band simulated.
    pub band: Band,
    /// Lower-left corner of the grid (m).
    pub origin: DVec2,
    /// Cell size (m).
    pub cell_m: f64,
    /// Number of columns.
    pub cols: usize,
    /// Number of rows.
    pub rows: usize,
    /// Best-server power per cell, row-major, dBm.
    pub power_dbm: Vec<f32>,
    /// Index into `SimRequest::routers` of the best server per cell ([`NO_ROUTER`] if none).
    pub best_router: Vec<u16>,
}

impl FloorResult {
    /// Centre of the cell `(col, row)` in metres.
    pub fn cell_center(&self, col: usize, row: usize) -> DVec2 {
        self.origin + DVec2::new(col as f64 + 0.5, row as f64 + 0.5) * self.cell_m
    }

    /// Row-major index of `(col, row)`.
    pub fn index(&self, col: usize, row: usize) -> usize {
        row * self.cols + col
    }

    /// Cell containing the model point `p`, if inside the grid.
    pub fn cell_at(&self, p: DVec2) -> Option<(usize, usize)> {
        let rel = (p - self.origin) / self.cell_m;
        if rel.x < 0.0 || rel.y < 0.0 {
            return None;
        }
        let (c, r) = (rel.x as usize, rel.y as usize);
        (c < self.cols && r < self.rows).then_some((c, r))
    }

    /// Best-server power at `p`, if inside the grid.
    pub fn power_at(&self, p: DVec2) -> Option<f32> {
        let (c, r) = self.cell_at(p)?;
        self.power_dbm.get(self.index(c, r)).copied()
    }
}

/// A propagation model. Implementations must be deterministic: the same input gives the same
/// output whatever the number of threads.
pub trait PropagationModel: Send + Sync {
    /// Simulates one floor for the band of `req`. Reads only its arguments and writes only the
    /// returned result. Checks `ctl` for cancellation and reports progress through it.
    fn simulate_floor(
        &self,
        scene: &Scene,
        req: &SimRequest,
        ctl: &JobControl,
    ) -> Result<FloorResult, SimError>;

    /// Power (dBm) that router number `router` (index in `req.routers`) delivers at the point
    /// `rx` of the target floor, at the receiver height of the settings. Used by tests and by
    /// calibration.
    fn received_power_dbm(&self, scene: &Scene, req: &SimRequest, router: usize, rx: DVec2) -> f64;

    /// Times the work of a simulation of `req` on a sample of cells: the receiver-independent
    /// preparation, then the best-server power at `points` (evaluated like grid cells, in
    /// parallel on the current pool). Used to choose the quality level.
    fn probe_cost(&self, scene: &Scene, req: &SimRequest, points: &[DVec2]) -> ProbeCost;
}
