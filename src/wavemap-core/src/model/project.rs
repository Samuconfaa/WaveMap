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
use crate::throughput_table::ThroughputTable;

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
    /// Throughput table (schema v2).
    pub throughput: ThroughputTable,
    next_id: u64,
}

fn check_point(name: &str, p: DVec2) -> Result<(), ValidationError> {
    check_range(name, p.x, -MAX_COORD_M, MAX_COORD_M)?;
    check_range(name, p.y, -MAX_COORD_M, MAX_COORD_M)
}

impl Project {
    /// Rebuilds a project from already-parsed parts (used by persistence). The caller must run
    /// [`Project::check_integrity`] afterwards: nothing is validated here.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn from_parts(
        name: String,
        floors: Vec<Floor>,
        routers: Vec<RouterInstance>,
        settings: SimSettings,
        attenuation: AttenuationTable,
        reflection: ReflectionTable,
        slab: SlabTable,
        throughput: ThroughputTable,
        next_id: u64,
    ) -> Self {
        Self {
            name,
            floors,
            routers,
            settings,
            attenuation,
            reflection,
            slab,
            throughput,
            next_id,
        }
    }

    /// Next id that will be handed out (persisted so ids are never reused).
    pub fn next_id(&self) -> u64 {
        self.next_id
    }

    /// Full consistency check of a project that did not come from the builders (loaded files,
    /// E18) or is about to be written: finite values in range, unique ids below `next_id`,
    /// valid cross references, valid settings and tables.
    pub fn check_integrity(&self) -> Result<(), CoreError> {
        let mut seen = std::collections::HashSet::new();
        let mut claim = |id: u64| -> Result<(), CoreError> {
            if id >= self.next_id || !seen.insert(id) {
                return Err(CoreError::InvalidParameter {
                    name: "id",
                    reason: format!("id {id} is duplicated or not below next_id"),
                });
            }
            Ok(())
        };
        for floor in &self.floors {
            claim(floor.id.0)?;
            check_range("elevation_m", floor.elevation_m, -100.0, 1000.0)?;
            for w in &floor.walls {
                claim(w.id.0)?;
                check_point("wall_a_m", w.a)?;
                check_point("wall_b_m", w.b)?;
                check_range(
                    "thickness_cm",
                    w.thickness_cm,
                    f64::MIN_POSITIVE,
                    MAX_THICKNESS_CM,
                )?;
            }
            for o in &floor.openings {
                claim(o.id.0)?;
                if !floor.walls.iter().any(|w| w.id == o.wall) {
                    return Err(CoreError::NotFound {
                        kind: "wall",
                        id: o.wall.0,
                    });
                }
                check_range("offset_m", o.offset_m, 0.0, MAX_COORD_M)?;
                check_range("width_m", o.width_m, f64::MIN_POSITIVE, MAX_COORD_M)?;
                check_range(
                    "thickness_cm",
                    o.thickness_cm,
                    f64::MIN_POSITIVE,
                    MAX_THICKNESS_CM,
                )?;
            }
            for r in &floor.rooms {
                claim(r.id.0)?;
                check_point("room_seed_m", r.seed)?;
            }
        }
        for r in &self.routers {
            claim(r.id.0)?;
            if self.floor(r.floor).is_none() {
                return Err(CoreError::NotFound {
                    kind: "floor",
                    id: r.floor.0,
                });
            }
            r.validate()?;
        }
        self.settings.validate()?;
        self.attenuation.validate()?;
        self.reflection.validate()?;
        self.slab.validate()?;
        self.throughput.validate()?;
        Ok(())
    }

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
            throughput: ThroughputTable::default(),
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

    /// Removes a wall and the openings hosted on it. Returns `false` if the wall does not exist.
    pub fn remove_wall(&mut self, floor: FloorId, wall: WallId) -> bool {
        let Ok(f) = self.floor_mut(floor) else {
            return false;
        };
        let before = f.walls.len();
        f.walls.retain(|w| w.id != wall);
        f.openings.retain(|o| o.wall != wall);
        f.walls.len() != before
    }

    /// Removes an opening. Returns `false` if it does not exist.
    pub fn remove_opening(&mut self, floor: FloorId, opening: OpeningId) -> bool {
        let Ok(f) = self.floor_mut(floor) else {
            return false;
        };
        let before = f.openings.len();
        f.openings.retain(|o| o.id != opening);
        f.openings.len() != before
    }

    /// Removes a named room. Returns `false` if it does not exist.
    pub fn remove_room(&mut self, floor: FloorId, room: RoomId) -> bool {
        let Ok(f) = self.floor_mut(floor) else {
            return false;
        };
        let before = f.rooms.len();
        f.rooms.retain(|r| r.id != room);
        f.rooms.len() != before
    }

    /// Removes a floor with its walls, openings, rooms and the routers placed on it.
    /// Returns `false` if it does not exist.
    pub fn remove_floor(&mut self, floor: FloorId) -> bool {
        let before = self.floors.len();
        self.floors.retain(|f| f.id != floor);
        self.routers.retain(|r| r.floor != floor);
        self.floors.len() != before
    }

    /// Mutable access to a floor (rename, slab material, reorder-safe edits).
    pub fn floor_mut_by_id(&mut self, id: FloorId) -> Option<&mut Floor> {
        self.floors.iter_mut().find(|f| f.id == id)
    }

    /// Router by id.
    pub fn router(&self, id: RouterId) -> Option<&RouterInstance> {
        self.routers.iter().find(|r| r.id == id)
    }

    /// Removes a router. Returns `false` if it does not exist.
    pub fn remove_router(&mut self, id: RouterId) -> bool {
        let before = self.routers.len();
        self.routers.retain(|r| r.id != id);
        self.routers.len() != before
    }

    /// Moves a router to another floor, keeping its position on the plan.
    pub fn move_router_to_floor(&mut self, id: RouterId, floor: FloorId) -> Result<(), CoreError> {
        self.floor_mut(floor)?;
        if let Some(r) = self.routers.iter_mut().find(|r| r.id == id) {
            r.floor = floor;
        }
        Ok(())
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

    #[test]
    fn removing_a_wall_removes_its_openings() {
        let mut prj = Project::new("t");
        let f = prj.add_floor("G", 0.0, Material::Brick).unwrap();
        let w = prj
            .add_wall(f, p(0.0, 0.0), p(4.0, 0.0), Material::Brick, 12.0)
            .unwrap();
        prj.add_opening(
            f,
            w,
            OpeningKind::Door,
            1.0,
            0.9,
            Material::Wood,
            4.0,
            false,
        )
        .unwrap();
        assert!(prj.remove_wall(f, w));
        assert!(!prj.remove_wall(f, w));
        assert!(prj.floors[0].openings.is_empty());
        assert!(prj.check_integrity().is_ok());
    }

    #[test]
    fn removing_a_floor_removes_its_routers() {
        let mut prj = Project::new("t");
        let f = prj.add_floor("G", 0.0, Material::Brick).unwrap();
        prj.add_router(f, "r", p(1.0, 1.0), 1.0, 0.0, RouterSpec::generic())
            .unwrap();
        assert!(prj.remove_floor(f));
        assert!(prj.routers.is_empty() && prj.floors.is_empty());
    }

    #[test]
    fn routers_can_be_removed_and_moved_between_floors() {
        let mut prj = Project::new("t");
        let f0 = prj.add_floor("G", 0.0, Material::Brick).unwrap();
        let f1 = prj.add_floor("1", 3.0, Material::Brick).unwrap();
        let r = prj
            .add_router(f0, "r", p(1.0, 1.0), 1.0, 0.0, RouterSpec::generic())
            .unwrap();
        prj.move_router_to_floor(r, f1).unwrap();
        assert_eq!(prj.router(r).unwrap().floor, f1);
        assert!(prj.check_integrity().is_ok());
        assert!(prj.remove_router(r));
        assert!(!prj.remove_router(r));
    }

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
