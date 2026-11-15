//! Domain model: project, floors, walls, openings, rooms and routers.

mod floor;
mod project;
mod room;
mod router;
mod wall;

pub use floor::Floor;
pub use project::Project;
pub use room::Room;
pub use router::{AntennaPattern, RouterInstance, RouterSpec, WifiStandard};
pub use wall::{Opening, OpeningKind, Wall};

use serde::{Deserialize, Serialize};

macro_rules! id_type {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(pub u64);
    };
}

id_type!(
    /// Stable identifier of a [`Floor`].
    FloorId
);
id_type!(
    /// Stable identifier of a [`Wall`].
    WallId
);
id_type!(
    /// Stable identifier of an [`Opening`].
    OpeningId
);
id_type!(
    /// Stable identifier of a [`Room`].
    RoomId
);
id_type!(
    /// Stable identifier of a [`RouterInstance`].
    RouterId
);
