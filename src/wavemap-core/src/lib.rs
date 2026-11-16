//! Domain model, geometry, validation and persistence for WaveMap RF.
//!
//! No dependency on UI or on rayon (see `docs/architecture.md`).
#![forbid(unsafe_code)]
#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]

pub mod error;
pub mod fixtures;
pub mod geometry;
pub mod materials;
pub mod measurements;
pub mod model;
pub mod persistence;
pub mod preferences;
pub mod rooms;
pub mod router_db;
pub mod settings;
pub mod throughput_table;
pub mod validation;

pub use error::{CoreError, ValidationError};
pub use materials::{AttenuationTable, Band, Material, PerBand, ReflectionTable, SlabTable};
pub use measurements::{Measurement, MeasurementError, MeasurementSet, RowProblem};
pub use model::{
    AntennaPattern, Floor, FloorId, Opening, OpeningId, OpeningKind, Project, Room, RoomId,
    RouterId, RouterInstance, RouterSpec, Wall, WallId, WifiStandard,
};
pub use persistence::{PersistError, load_project, save_project};
pub use preferences::{Preferences, Theme};
pub use router_db::{DbWarning, RouterCatalog, RouterDb, RouterDbError, RouterEntry};
pub use settings::SimSettings;
pub use throughput_table::{PerStandard, ThroughputTable, WidthFactors};
pub use validation::{Issue, IssueKind, Severity, validate_floor, validate_project};
