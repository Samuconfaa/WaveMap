//! Walls and openings (doors, windows).

use glam::DVec2;
use serde::{Deserialize, Serialize};

use super::{OpeningId, WallId};
use crate::materials::Material;

/// A straight wall segment on a floor, described by its centre line.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Wall {
    /// Stable id.
    pub id: WallId,
    /// First end point (metres).
    pub a: DVec2,
    /// Second end point (metres).
    pub b: DVec2,
    /// Wall material.
    pub material: Material,
    /// Thickness in centimetres (must be > 0).
    pub thickness_cm: f64,
}

impl Wall {
    /// Length of the centre line in metres.
    pub fn length_m(&self) -> f64 {
        self.a.distance(self.b)
    }
}

/// Kind of opening.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum OpeningKind {
    /// Door (can be open or closed).
    Door,
    /// Window.
    Window,
}

/// A door or window placed on a wall.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Opening {
    /// Stable id.
    pub id: OpeningId,
    /// Host wall.
    pub wall: WallId,
    /// Door or window.
    pub kind: OpeningKind,
    /// Distance from wall end `a` to the start of the opening, in metres.
    pub offset_m: f64,
    /// Opening width in metres.
    pub width_m: f64,
    /// Material of the leaf (door) or pane (window).
    pub material: Material,
    /// Thickness of the leaf or pane in centimetres.
    pub thickness_cm: f64,
    /// Open doors do not attenuate; ignored for windows.
    pub open: bool,
}
