//! Named rooms.
//!
//! The room *geometry* is never stored: it is derived from closed cycles of walls
//! (see [`crate::rooms`], decision D13). A [`Room`] only attaches a name to the cycle that
//! contains its seed point.

use glam::DVec2;
use serde::{Deserialize, Serialize};

use super::RoomId;

/// A named room identified by a seed point inside it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Room {
    /// Stable id.
    pub id: RoomId,
    /// User-visible name.
    pub name: String,
    /// A point strictly inside the room (metres).
    pub seed: DVec2,
}
