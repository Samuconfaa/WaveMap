//! Domain model, geometry, validation and persistence for WaveMap RF.
//!
//! No dependency on UI or on rayon (see `docs/architecture.md`).
#![forbid(unsafe_code)]

pub mod error;

pub use error::CoreError;
