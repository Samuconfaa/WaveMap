//! Latest schema of the project file (v2): serde DTOs and conversions from/to the domain model.
//!
//! The DTOs decouple the file format from the domain types, so renaming a domain field never
//! changes what is written to disk. Older files are brought to this schema by the JSON
//! migrations in `migrate.rs` *before* they reach these DTOs, so only the latest schema needs
//! types here. The `V1` suffix marks types unchanged since schema v1; `V2` marks types added or
//! changed in v2 (`tables.throughput`, it-10). Any incompatible change bumps
//! [`SCHEMA_VERSION`] and adds a migration step with a test.
//!
//! Format notes: ids are plain integers, points are `[x, y]` arrays in metres, enums are
//! `snake_case` strings, material tables are maps keyed by material name (so the file does not
//! depend on the in-memory table order).

use std::collections::BTreeMap;

use glam::DVec2;
use serde::{Deserialize, Serialize};

use crate::error::CoreError;
use crate::materials::{AttenuationTable, Band, Material, PerBand, ReflectionTable, SlabTable};
use crate::model::{
    AntennaPattern, Floor, FloorId, Opening, OpeningId, OpeningKind, Project, Room, RoomId,
    RouterId, RouterInstance, RouterSpec, Wall, WallId, WifiStandard,
};
use crate::settings::SimSettings;
use crate::throughput_table::{PerStandard, ThroughputTable, WidthFactors};

/// Value of `schema_version` written by this module.
pub const SCHEMA_VERSION: u32 = 2;

/// Root object of a `.wmap.json` file (latest schema).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProjectFile {
    /// Always [`SCHEMA_VERSION`].
    pub schema_version: u32,
    /// Version of the app that wrote the file (informative).
    pub app_version: String,
    /// Project name.
    pub name: String,
    /// Next free id (ids are never reused).
    pub next_id: u64,
    /// Floors.
    pub floors: Vec<FloorV1>,
    /// Routers of all floors, each with a copy of its spec.
    pub routers: Vec<RouterV1>,
    /// Simulation settings.
    pub settings: SettingsV1,
    /// Material tables.
    pub tables: TablesV2,
}

/// Value on each band.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PerBandV1<T> {
    /// 2.4 GHz.
    pub ghz_2_4: T,
    /// 5 GHz.
    pub ghz_5: T,
}

impl<T> From<PerBand<T>> for PerBandV1<T> {
    fn from(v: PerBand<T>) -> Self {
        Self {
            ghz_2_4: v.ghz2_4,
            ghz_5: v.ghz5,
        }
    }
}

impl<T> From<PerBandV1<T>> for PerBand<T> {
    fn from(v: PerBandV1<T>) -> Self {
        Self {
            ghz2_4: v.ghz_2_4,
            ghz5: v.ghz_5,
        }
    }
}

/// Material names as written in the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MaterialV1 {
    /// Plasterboard.
    Drywall,
    /// Brick.
    Brick,
    /// Reinforced concrete.
    ReinforcedConcrete,
    /// Glass.
    Glass,
    /// Wood.
    Wood,
}

impl From<Material> for MaterialV1 {
    fn from(m: Material) -> Self {
        match m {
            Material::Drywall => Self::Drywall,
            Material::Brick => Self::Brick,
            Material::ReinforcedConcrete => Self::ReinforcedConcrete,
            Material::Glass => Self::Glass,
            Material::Wood => Self::Wood,
        }
    }
}

impl From<MaterialV1> for Material {
    fn from(m: MaterialV1) -> Self {
        match m {
            MaterialV1::Drywall => Self::Drywall,
            MaterialV1::Brick => Self::Brick,
            MaterialV1::ReinforcedConcrete => Self::ReinforcedConcrete,
            MaterialV1::Glass => Self::Glass,
            MaterialV1::Wood => Self::Wood,
        }
    }
}

/// Wi-Fi standard as written in the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StandardV1 {
    /// 802.11n.
    N,
    /// 802.11ac.
    Ac,
    /// 802.11ax.
    Ax,
    /// 802.11be.
    Be,
}

impl From<WifiStandard> for StandardV1 {
    fn from(s: WifiStandard) -> Self {
        match s {
            WifiStandard::N => Self::N,
            WifiStandard::Ac => Self::Ac,
            WifiStandard::Ax => Self::Ax,
            WifiStandard::Be => Self::Be,
        }
    }
}

impl From<StandardV1> for WifiStandard {
    fn from(s: StandardV1) -> Self {
        match s {
            StandardV1::N => Self::N,
            StandardV1::Ac => Self::Ac,
            StandardV1::Ax => Self::Ax,
            StandardV1::Be => Self::Be,
        }
    }
}

/// Opening kind as written in the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OpeningKindV1 {
    /// Door.
    Door,
    /// Window.
    Window,
}

/// Antenna pattern as written in the file (`{"kind": "omni"}` or `{"kind": "directional", ...}`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PatternV1 {
    /// Same gain everywhere.
    Omni,
    /// Directional lobe.
    Directional {
        /// Half-power beamwidth.
        beamwidth_deg: f64,
        /// Front-to-back ratio.
        front_to_back_db: f64,
    },
}

/// A floor.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FloorV1 {
    /// Id.
    pub id: u64,
    /// Name.
    pub name: String,
    /// Elevation above ground.
    pub elevation_m: f64,
    /// Slab material below the floor.
    pub slab_material: MaterialV1,
    /// Walls.
    pub walls: Vec<WallV1>,
    /// Doors and windows.
    pub openings: Vec<OpeningV1>,
    /// Named rooms.
    pub rooms: Vec<RoomV1>,
}

/// A wall.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WallV1 {
    /// Id.
    pub id: u64,
    /// First end point `[x, y]` in metres.
    pub a: [f64; 2],
    /// Second end point `[x, y]` in metres.
    pub b: [f64; 2],
    /// Material.
    pub material: MaterialV1,
    /// Thickness.
    pub thickness_cm: f64,
}

/// A door or window.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OpeningV1 {
    /// Id.
    pub id: u64,
    /// Host wall id.
    pub wall: u64,
    /// Door or window.
    pub kind: OpeningKindV1,
    /// Distance from wall end `a`.
    pub offset_m: f64,
    /// Width.
    pub width_m: f64,
    /// Leaf / pane material.
    pub material: MaterialV1,
    /// Leaf / pane thickness.
    pub thickness_cm: f64,
    /// Open door flag.
    pub open: bool,
}

/// A named room.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RoomV1 {
    /// Id.
    pub id: u64,
    /// Name.
    pub name: String,
    /// Seed point `[x, y]` in metres.
    pub seed: [f64; 2],
}

/// A router instance with the copy of its spec.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RouterV1 {
    /// Id.
    pub id: u64,
    /// Name.
    pub name: String,
    /// Floor id.
    pub floor: u64,
    /// Position `[x, y]` in metres.
    pub position_m: [f64; 2],
    /// Height above the floor.
    pub height_m: f64,
    /// Orientation, degrees counter-clockwise from +X.
    pub orientation_deg: f64,
    /// Copy of the catalogue spec, so the project opens without the catalogue entry.
    pub spec: RouterSpecV1,
}

/// Router spec snapshot.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RouterSpecV1 {
    /// Catalogue id.
    pub id: String,
    /// Vendor.
    pub vendor: String,
    /// Model.
    pub model: String,
    /// Standard.
    pub standard: StandardV1,
    /// Antenna count.
    pub antennas: u8,
    /// TX power per band.
    pub tx_power_dbm: PerBandV1<f64>,
    /// Antenna gain per band.
    pub antenna_gain_dbi: PerBandV1<f64>,
    /// Channel width per band.
    pub channel_width_mhz: PerBandV1<u16>,
    /// Radiation pattern.
    pub pattern: PatternV1,
}

/// Simulation settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SettingsV1 {
    /// Grid cell size.
    pub grid_m: f64,
    /// Receiver height.
    pub receiver_height_m: f64,
    /// Receiver gain.
    pub receiver_gain_dbi: f64,
    /// Sensitivity.
    pub sensitivity_dbm: f64,
    /// Dead-zone threshold.
    pub dead_zone_dbm: f64,
    /// Path-loss exponent per band.
    pub path_loss_exponent: PerBandV1<f64>,
    /// Max reflection order.
    pub reflection_order: u8,
    /// Max diffraction order.
    pub diffraction_order: u8,
    /// Time budget per floor.
    pub time_budget_s: f64,
}

/// Material tables, keyed by material name. Every material must be present.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TablesV2 {
    /// Transmission attenuation in dB per cm.
    pub attenuation_db_per_cm: BTreeMap<MaterialV1, PerBandV1<f64>>,
    /// Reflection loss in dB.
    pub reflection_loss_db: BTreeMap<MaterialV1, f64>,
    /// Slab loss in dB.
    pub slab_loss_db: BTreeMap<MaterialV1, PerBandV1<f64>>,
    /// Throughput table (added in v2).
    pub throughput: ThroughputV2,
}

/// One list per Wi-Fi standard.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PerStandardV2 {
    /// 802.11n.
    pub n: Vec<f64>,
    /// 802.11ac.
    pub ac: Vec<f64>,
    /// 802.11ax.
    pub ax: Vec<f64>,
    /// 802.11be.
    pub be: Vec<f64>,
}

/// Width factors relative to 20 MHz.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WidthFactorsV2 {
    /// 40 MHz.
    pub mhz_40: f64,
    /// 80 MHz.
    pub mhz_80: f64,
    /// 160 MHz.
    pub mhz_160: f64,
}

/// Throughput table as written in the file (see `docs/api-notes.md`, section 4).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ThroughputV2 {
    /// MAC efficiency.
    pub mac_efficiency: f64,
    /// Per-stream PHY rate at 20 MHz, by MCS.
    pub rate_20mhz_mbps: PerStandardV2,
    /// Width factors of 802.11n/ac.
    pub width_factor_n_ac: WidthFactorsV2,
    /// Width factors of 802.11ax/be.
    pub width_factor_ax_be: WidthFactorsV2,
    /// Minimum RSSI by MCS at 20 MHz.
    pub min_rssi_20mhz_dbm: Vec<f64>,
}

impl From<&ThroughputTable> for ThroughputV2 {
    fn from(t: &ThroughputTable) -> Self {
        let w = |f: &WidthFactors| WidthFactorsV2 {
            mhz_40: f.mhz40,
            mhz_80: f.mhz80,
            mhz_160: f.mhz160,
        };
        let r = &t.rate_20mhz_mbps;
        Self {
            mac_efficiency: t.mac_efficiency,
            rate_20mhz_mbps: PerStandardV2 {
                n: r.n.clone(),
                ac: r.ac.clone(),
                ax: r.ax.clone(),
                be: r.be.clone(),
            },
            width_factor_n_ac: w(&t.width_factor_n_ac),
            width_factor_ax_be: w(&t.width_factor_ax_be),
            min_rssi_20mhz_dbm: t.min_rssi_20mhz_dbm.clone(),
        }
    }
}

impl From<ThroughputV2> for ThroughputTable {
    fn from(t: ThroughputV2) -> Self {
        let w = |f: WidthFactorsV2| WidthFactors {
            mhz40: f.mhz_40,
            mhz80: f.mhz_80,
            mhz160: f.mhz_160,
        };
        let r = t.rate_20mhz_mbps;
        Self {
            mac_efficiency: t.mac_efficiency,
            rate_20mhz_mbps: PerStandard {
                n: r.n,
                ac: r.ac,
                ax: r.ax,
                be: r.be,
            },
            width_factor_n_ac: w(t.width_factor_n_ac),
            width_factor_ax_be: w(t.width_factor_ax_be),
            min_rssi_20mhz_dbm: t.min_rssi_20mhz_dbm,
        }
    }
}

fn pt(p: DVec2) -> [f64; 2] {
    [p.x, p.y]
}

fn dv(p: [f64; 2]) -> DVec2 {
    DVec2::new(p[0], p[1])
}

fn missing(name: &'static str, m: Material) -> CoreError {
    CoreError::InvalidParameter {
        name,
        reason: format!("missing entry for material {m:?}"),
    }
}

impl From<&Project> for ProjectFile {
    fn from(p: &Project) -> Self {
        let floors = p
            .floors
            .iter()
            .map(|f| FloorV1 {
                id: f.id.0,
                name: f.name.clone(),
                elevation_m: f.elevation_m,
                slab_material: f.slab_material.into(),
                walls: f
                    .walls
                    .iter()
                    .map(|w| WallV1 {
                        id: w.id.0,
                        a: pt(w.a),
                        b: pt(w.b),
                        material: w.material.into(),
                        thickness_cm: w.thickness_cm,
                    })
                    .collect(),
                openings: f
                    .openings
                    .iter()
                    .map(|o| OpeningV1 {
                        id: o.id.0,
                        wall: o.wall.0,
                        kind: match o.kind {
                            OpeningKind::Door => OpeningKindV1::Door,
                            OpeningKind::Window => OpeningKindV1::Window,
                        },
                        offset_m: o.offset_m,
                        width_m: o.width_m,
                        material: o.material.into(),
                        thickness_cm: o.thickness_cm,
                        open: o.open,
                    })
                    .collect(),
                rooms: f
                    .rooms
                    .iter()
                    .map(|r| RoomV1 {
                        id: r.id.0,
                        name: r.name.clone(),
                        seed: pt(r.seed),
                    })
                    .collect(),
            })
            .collect();
        let routers = p
            .routers
            .iter()
            .map(|r| RouterV1 {
                id: r.id.0,
                name: r.name.clone(),
                floor: r.floor.0,
                position_m: pt(r.position),
                height_m: r.height_m,
                orientation_deg: r.rotation_deg,
                spec: RouterSpecV1 {
                    id: r.spec.id.clone(),
                    vendor: r.spec.vendor.clone(),
                    model: r.spec.model.clone(),
                    standard: r.spec.standard.into(),
                    antennas: r.spec.antennas,
                    tx_power_dbm: r.spec.tx_power_dbm.into(),
                    antenna_gain_dbi: r.spec.antenna_gain_dbi.into(),
                    channel_width_mhz: r.spec.channel_width_mhz.into(),
                    pattern: match r.spec.pattern {
                        AntennaPattern::Omni => PatternV1::Omni,
                        AntennaPattern::Directional {
                            beamwidth_deg,
                            front_to_back_db,
                        } => PatternV1::Directional {
                            beamwidth_deg,
                            front_to_back_db,
                        },
                    },
                },
            })
            .collect();
        let s = &p.settings;
        let mut tables = TablesV2 {
            attenuation_db_per_cm: BTreeMap::new(),
            reflection_loss_db: BTreeMap::new(),
            slab_loss_db: BTreeMap::new(),
            throughput: (&p.throughput).into(),
        };
        for m in Material::ALL {
            tables.attenuation_db_per_cm.insert(
                m.into(),
                PerBandV1 {
                    ghz_2_4: p.attenuation.get_db_per_cm(m, Band::Ghz2_4),
                    ghz_5: p.attenuation.get_db_per_cm(m, Band::Ghz5),
                },
            );
            tables
                .reflection_loss_db
                .insert(m.into(), p.reflection.get_db(m));
            tables.slab_loss_db.insert(
                m.into(),
                PerBandV1 {
                    ghz_2_4: p.slab.get_db(m, Band::Ghz2_4),
                    ghz_5: p.slab.get_db(m, Band::Ghz5),
                },
            );
        }
        Self {
            schema_version: SCHEMA_VERSION,
            app_version: env!("CARGO_PKG_VERSION").to_owned(),
            name: p.name.clone(),
            next_id: p.next_id(),
            floors,
            routers,
            settings: SettingsV1 {
                grid_m: s.grid_m,
                receiver_height_m: s.receiver_height_m,
                receiver_gain_dbi: s.receiver_gain_dbi,
                sensitivity_dbm: s.sensitivity_dbm,
                dead_zone_dbm: s.dead_zone_threshold_dbm,
                path_loss_exponent: s.path_loss_exponent.into(),
                reflection_order: s.max_reflection_order,
                diffraction_order: s.max_diffraction_order,
                time_budget_s: s.time_budget_s,
            },
            tables,
        }
    }
}

impl TryFrom<ProjectFile> for Project {
    type Error = CoreError;

    /// Converts the DTO and runs [`Project::check_integrity`]: the result is always consistent.
    fn try_from(f: ProjectFile) -> Result<Self, CoreError> {
        let floors = f
            .floors
            .into_iter()
            .map(|fl| Floor {
                id: FloorId(fl.id),
                name: fl.name,
                elevation_m: fl.elevation_m,
                slab_material: fl.slab_material.into(),
                walls: fl
                    .walls
                    .into_iter()
                    .map(|w| Wall {
                        id: WallId(w.id),
                        a: dv(w.a),
                        b: dv(w.b),
                        material: w.material.into(),
                        thickness_cm: w.thickness_cm,
                    })
                    .collect(),
                openings: fl
                    .openings
                    .into_iter()
                    .map(|o| Opening {
                        id: OpeningId(o.id),
                        wall: WallId(o.wall),
                        kind: match o.kind {
                            OpeningKindV1::Door => OpeningKind::Door,
                            OpeningKindV1::Window => OpeningKind::Window,
                        },
                        offset_m: o.offset_m,
                        width_m: o.width_m,
                        material: o.material.into(),
                        thickness_cm: o.thickness_cm,
                        open: o.open,
                    })
                    .collect(),
                rooms: fl
                    .rooms
                    .into_iter()
                    .map(|r| Room {
                        id: RoomId(r.id),
                        name: r.name,
                        seed: dv(r.seed),
                    })
                    .collect(),
            })
            .collect();
        let routers = f
            .routers
            .into_iter()
            .map(|r| RouterInstance {
                id: RouterId(r.id),
                name: r.name,
                floor: FloorId(r.floor),
                position: dv(r.position_m),
                height_m: r.height_m,
                rotation_deg: r.orientation_deg,
                spec: RouterSpec {
                    id: r.spec.id,
                    vendor: r.spec.vendor,
                    model: r.spec.model,
                    standard: r.spec.standard.into(),
                    antennas: r.spec.antennas,
                    tx_power_dbm: r.spec.tx_power_dbm.into(),
                    antenna_gain_dbi: r.spec.antenna_gain_dbi.into(),
                    channel_width_mhz: r.spec.channel_width_mhz.into(),
                    pattern: match r.spec.pattern {
                        PatternV1::Omni => AntennaPattern::Omni,
                        PatternV1::Directional {
                            beamwidth_deg,
                            front_to_back_db,
                        } => AntennaPattern::Directional {
                            beamwidth_deg,
                            front_to_back_db,
                        },
                    },
                },
            })
            .collect();
        let s = f.settings;
        let settings = SimSettings {
            grid_m: s.grid_m,
            receiver_height_m: s.receiver_height_m,
            receiver_gain_dbi: s.receiver_gain_dbi,
            sensitivity_dbm: s.sensitivity_dbm,
            dead_zone_threshold_dbm: s.dead_zone_dbm,
            path_loss_exponent: s.path_loss_exponent.into(),
            max_reflection_order: s.reflection_order,
            max_diffraction_order: s.diffraction_order,
            time_budget_s: s.time_budget_s,
        };
        // Setters validate each value; a missing material is an error, never a silent default.
        let mut attenuation = AttenuationTable::default();
        let mut reflection = ReflectionTable::default();
        let mut slab = SlabTable::default();
        for m in Material::ALL {
            let key = MaterialV1::from(m);
            let a = f
                .tables
                .attenuation_db_per_cm
                .get(&key)
                .ok_or_else(|| missing("attenuation_db_per_cm", m))?;
            attenuation.set_db_per_cm(m, Band::Ghz2_4, a.ghz_2_4)?;
            attenuation.set_db_per_cm(m, Band::Ghz5, a.ghz_5)?;
            let r = f
                .tables
                .reflection_loss_db
                .get(&key)
                .ok_or_else(|| missing("reflection_loss_db", m))?;
            reflection.set_db(m, *r)?;
            let sl = f
                .tables
                .slab_loss_db
                .get(&key)
                .ok_or_else(|| missing("slab_loss_db", m))?;
            slab.set_db(m, Band::Ghz2_4, sl.ghz_2_4)?;
            slab.set_db(m, Band::Ghz5, sl.ghz_5)?;
        }
        let project = Project::from_parts(
            f.name,
            floors,
            routers,
            settings,
            attenuation,
            reflection,
            slab,
            f.tables.throughput.into(),
            f.next_id,
        );
        project.check_integrity()?;
        Ok(project)
    }
}
