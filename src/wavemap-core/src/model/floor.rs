//! A building floor.

use serde::{Deserialize, Serialize};

use super::{FloorId, Opening, Room, Wall};
use crate::materials::Material;

/// One floor of the building with its walls, openings and named rooms.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Floor {
    /// Stable id.
    pub id: FloorId,
    /// User-visible name.
    pub name: String,
    /// Height of the floor level above ground, in metres.
    pub elevation_m: f64,
    /// Material of the slab below this floor (used for inter-floor loss).
    pub slab_material: Material,
    /// Walls of this floor.
    pub walls: Vec<Wall>,
    /// Doors and windows of this floor.
    pub openings: Vec<Opening>,
    /// Named rooms of this floor.
    pub rooms: Vec<Room>,
}
