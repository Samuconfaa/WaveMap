//! The project: floors, routers, settings and material tables.

use glam::DVec2;
use serde::{Deserialize, Serialize};

use super::{
    Floor, FloorId, Opening, OpeningId, OpeningKind, Room, RoomId, RouterId, RouterInstance,
    RouterSpec, Wall, WallId,
};
use crate::error::{CoreError, ValidationError, check_range};
use crate::materials::{AttenuationTable, Material, ReflectionTable, SlabTable};
use crate::settings::SimSettings;

/// Largest coordinate magnitude accepted by the builders (a 100 km plan is already absurd).
const MAX_COORD_M: f64 = 100_000.0;
/// Largest wall/opening thickness accepted by the builders.
const MAX_THICKNESS_CM: f64 = 200.0;

/// A whole project. Ids are unique across the project and never reused.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Project {
    /// Project name.
    pub name: String,
    /// Floors, in the order given by the user.
    pub floors: Vec<Floor>,
    /// Routers on all floors.
    pub routers: Vec<RouterInstance>,
    /// Simulation settings.
    pub settings: SimSettings,
    /// Transmission attenuation table.
    pub attenuation: AttenuationTable,
    /// Reflection loss table.
    pub reflection: ReflectionTable,
    /// Slab loss table.
    pub slab: SlabTable,
    next_id: u64,
}

fn check_point(name: &str, p: DVec2) -> Result<(), ValidationError> {
    check_range(name, p.x, -MAX_COORD_M, MAX_COORD_M)?;
    check_range(name, p.y, -MAX_COORD_M, MAX_COORD_M)
}

impl Project {
    /// Empty project with default settings and tables.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            floors: Vec::new(),
            routers: Vec::new(),
            settings: SimSettings::default(),
            attenuation: AttenuationTable::default(),
            reflection: ReflectionTable::default(),
            slab: SlabTable::default(),
            next_id: 1,
        }
    }

    fn alloc_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    /// Floor by id.
    pub fn floor(&self, id: FloorId) -> Option<&Floor> {
        self.floors.iter().find(|f| f.id == id)
    }

    fn floor_mut(&mut self, id: FloorId) -> Result<&mut Floor, CoreError> {
        self.floors
            .iter_mut()
            .find(|f| f.id == id)
            .ok_or(CoreError::NotFound {
                kind: "floor",
                id: id.0,
            })
    }

    /// Adds a floor.
    pub fn add_floor(
        &mut self,
        name: impl Into<String>,
        elevation_m: f64,
        slab_material: Material,
    ) -> Result<FloorId, CoreError> {
        check_range("elevation_m", elevation_m, -100.0, 1000.0)?;
        let id = FloorId(self.alloc_id());
        self.floors.push(Floor {
            id,
            name: name.into(),
            elevation_m,
            slab_material,
            walls: Vec::new(),
            openings: Vec::new(),
            rooms: Vec::new(),
        });
        Ok(id)
    }

    /// Adds a wall. Rejects non-finite coordinates and a non-positive or non-finite thickness
    /// (E10). A zero-length wall *is* accepted here and reported by validation (T01), so that
    /// the editor can show it to the user.
    pub fn add_wall(
        &mut self,
        floor: FloorId,
        a: DVec2,
        b: DVec2,
        material: Material,
        thickness_cm: f64,
    ) -> Result<WallId, CoreError> {
        check_point("wall_a_m", a)?;
        check_point("wall_b_m", b)?;
        check_range(
            "thickness_cm",
            thickness_cm,
            f64::MIN_POSITIVE,
            MAX_THICKNESS_CM,
        )?;
        self.floor_mut(floor)?; // fail before consuming an id
        let id = WallId(self.alloc_id());
        self.floor_mut(floor)?.walls.push(Wall {
            id,
            a,
            b,
            material,
            thickness_cm,
        });
        Ok(id)
    }

    /// Adds a door or window on a wall of `floor`. Offsets that overflow the wall are accepted
    /// and reported by validation (T07).
    #[allow(clippy::too_many_arguments)]
    pub fn add_opening(
        &mut self,
        floor: FloorId,
        wall: WallId,
        kind: OpeningKind,
        offset_m: f64,
        width_m: f64,
        material: Material,
        thickness_cm: f64,
        open: bool,
    ) -> Result<OpeningId, CoreError> {
        check_range("offset_m", offset_m, 0.0, MAX_COORD_M)?;
        check_range("width_m", width_m, f64::MIN_POSITIVE, MAX_COORD_M)?;
        check_range(
            "thickness_cm",
            thickness_cm,
            f64::MIN_POSITIVE,
            MAX_THICKNESS_CM,
        )?;
        if !self.floor_mut(floor)?.walls.iter().any(|w| w.id == wall) {
            return Err(CoreError::NotFound {
                kind: "wall",
                id: wall.0,
            });
        }
        let id = OpeningId(self.alloc_id());
        self.floor_mut(floor)?.openings.push(Opening {
            id,
            wall,
            kind,
            offset_m,
            width_m,
            material,
            thickness_cm,
            open,
        });
        Ok(id)
    }

    /// Adds a named room with a seed point.
    pub fn add_room(
        &mut self,
        floor: FloorId,
        name: impl Into<String>,
        seed: DVec2,
    ) -> Result<RoomId, CoreError> {
        check_point("room_seed_m", seed)?;
        self.floor_mut(floor)?;
        let id = RoomId(self.alloc_id());
        self.floor_mut(floor)?.rooms.push(Room {
            id,
            name: name.into(),
            seed,
        });
        Ok(id)
    }

    /// Places a router. The spec is copied into the instance (snapshot).
    pub fn add_router(
        &mut self,
        floor: FloorId,
        name: impl Into<String>,
        position: DVec2,
        height_m: f64,
        rotation_deg: f64,
        spec: RouterSpec,
    ) -> Result<RouterId, CoreError> {
        self.floor_mut(floor)?;
        let id = RouterId(self.alloc_id());
        let router = RouterInstance {
            id,
            name: name.into(),
            floor,
            position,
            height_m,
            rotation_deg,
            spec,
        };
        router.validate()?;
        self.routers.push(router);
        Ok(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(x: f64, y: f64) -> DVec2 {
        DVec2::new(x, y)
    }

    #[test]
    fn ids_are_unique_and_increasing() {
        let mut prj = Project::new("t");
        let f = prj
            .add_floor("Ground", 0.0, Material::ReinforcedConcrete)
            .unwrap();
        let w1 = prj
            .add_wall(f, p(0.0, 0.0), p(1.0, 0.0), Material::Brick, 12.0)
            .unwrap();
        let w2 = prj
            .add_wall(f, p(1.0, 0.0), p(1.0, 1.0), Material::Brick, 12.0)
            .unwrap();
        assert!(f.0 < w1.0 && w1.0 < w2.0);
    }

    /// E10: zero, negative or NaN thickness is rejected.
    #[test]
    fn e10_rejects_non_positive_thickness() {
        let mut prj = Project::new("t");
        let f = prj.add_floor("G", 0.0, Material::Wood).unwrap();
        for t in [0.0, -5.0, f64::NAN] {
            assert!(
                prj.add_wall(f, p(0.0, 0.0), p(1.0, 0.0), Material::Brick, t)
                    .is_err()
            );
        }
        assert!(prj.floor(f).unwrap().walls.is_empty());
    }

    #[test]
    fn unknown_floor_and_wall_are_reported() {
        let mut prj = Project::new("t");
        let missing = FloorId(99);
        assert!(matches!(
            prj.add_wall(missing, p(0.0, 0.0), p(1.0, 0.0), Material::Brick, 12.0),
            Err(CoreError::NotFound { kind: "floor", .. })
        ));
        let f = prj.add_floor("G", 0.0, Material::Wood).unwrap();
        assert!(matches!(
            prj.add_opening(
                f,
                WallId(77),
                OpeningKind::Door,
                0.0,
                0.9,
                Material::Wood,
                4.0,
                false
            ),
            Err(CoreError::NotFound { kind: "wall", .. })
        ));
    }

    #[test]
    fn router_keeps_a_spec_snapshot() {
        let mut prj = Project::new("t");
        let f = prj.add_floor("G", 0.0, Material::Wood).unwrap();
        let mut spec = RouterSpec::generic();
        let r = prj
            .add_router(f, "R1", p(1.0, 1.0), 2.0, 0.0, spec.clone())
            .unwrap();
        spec.tx_power_dbm.ghz5 = 30.0;
        let stored = prj.routers.iter().find(|x| x.id == r).unwrap();
        assert_eq!(stored.spec.tx_power_dbm.ghz5, 20.0);
    }
}
