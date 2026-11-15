//! Propagation engine for WaveMap RF (behind the `PropagationModel` trait).
//!
//! it-06: direct path only (`RayTracing2D`), wall and slab losses, best server, background
//! jobs with progress and cancellation. Reflections and diffraction arrive in it-07 / it-08.
#![forbid(unsafe_code)]
#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]

pub mod antenna;
pub mod combine;
pub mod interfloor;
pub mod job;
pub mod model_trait;
pub mod pathloss;
pub mod ray_tracing;
pub mod scene;
pub mod walls;

pub use job::{JobControl, JobHandle};
pub use model_trait::{
    FloorResult, NO_ROUTER, PropagationModel, RouterSnapshot, SimError, SimRequest,
};
pub use ray_tracing::RayTracing2D;
pub use scene::Scene;

/// Re-export so downstream crates can name core types through `sim` if needed.
pub use wavemap_core::CoreError;
