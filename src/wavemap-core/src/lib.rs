//! Domain model, geometry, validation and persistence for WaveMap RF.
//!
//! No dependency on UI or on rayon (see `docs/architecture.md`).
#![forbid(unsafe_code)]
#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]

pub mod error;
pub mod fixtures;
pub mod geometry;
pub mod materials;
pub mod model;
pub mod rooms;
pub mod settings;
pub mod validation;

pub use error::{CoreError, ValidationError};
pub use materials::{AttenuationTable, Band, Material, PerBand, ReflectionTable, SlabTable};
pub use model::{
    AntennaPattern, Floor, FloorId, Opening, OpeningId, OpeningKind, Project, Room, RoomId,
    RouterId, RouterInstance, RouterSpec, Wall, WallId, WifiStandard,
};
pub use settings::SimSettings;
pub use validation::{Issue, IssueKind, Severity, validate_floor, validate_project};
