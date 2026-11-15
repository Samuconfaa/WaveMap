//! Propagation engine for WaveMap RF (behind the `PropagationModel` trait, from it-06).
#![forbid(unsafe_code)]

/// Re-export so downstream crates can name core types through `sim` if needed.
pub use wavemap_core::CoreError;
