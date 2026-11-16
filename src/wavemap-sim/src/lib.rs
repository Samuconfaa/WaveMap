//! Propagation engine for WaveMap RF (behind the `PropagationModel` trait).
//!
//! `RayTracing2D`: direct path (it-06), specular reflections up to order 2 (it-07) and UTD
//! diffraction up to order 3 (it-08), wall and slab losses, incoherent sum, best server,
//! background jobs with progress, cancellation and controlled degradation (it-09); throughput and
//! dead zones computed from the stored powers (it-10).
#![forbid(unsafe_code)]
#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]

pub mod antenna;
pub mod calibration;
pub mod combine;
pub mod deadzone;
pub mod degrade;
pub mod diffraction;
pub mod interfloor;
pub mod job;
pub mod model_trait;
pub mod pathloss;
pub mod ray_tracing;
pub mod reflections;
pub mod scene;
pub mod throughput;
pub mod walls;

pub use degrade::{QualityLevel, QualityReport, SimOutput};
pub use job::{JobControl, JobHandle};
pub use model_trait::{
    FloorResult, NO_ROUTER, PropagationModel, RouterSnapshot, SimError, SimRequest,
};
pub use ray_tracing::RayTracing2D;
pub use scene::Scene;
pub use throughput::Link;

/// Re-export so downstream crates can name core types through `sim` if needed.
pub use wavemap_core::CoreError;
