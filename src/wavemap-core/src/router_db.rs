//! Router catalogue: the built-in database (embedded `routers.json`, read-only) plus the user
//! database in the configuration folder.
//!
//! Parsing is per entry: an invalid entry (zero or missing TX power, missing standard, duplicate
//! id...) is **discarded with a warning** and the other entries are still loaded (EC-06). The
//! user database cannot override an id of the built-in one. Values in the built-in file are
//! approximate "typical" figures for generic profiles, not measurements and not the data sheet
//! of any commercial model.

use std::collections::HashSet;
use std::fmt;
use std::path::{Path, PathBuf};

use directories::ProjectDirs;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;

use crate::materials::PerBand;
use crate::model::{AntennaPattern, RouterSpec, WifiStandard};
use crate::persistence::schema_v1::{PerBandV1, StandardV1};
use crate::persistence::{PersistError, read_text_limited, write_atomic_with};

/// Highest `db_version` this build understands.
pub const SUPPORTED_DB_VERSION: u32 = 1;
/// Largest router database file accepted.
pub const MAX_DB_BYTES: u64 = 5 * 1024 * 1024;
/// Default channel widths when an entry does not give them (spec defaults).
const DEFAULT_WIDTH_MHZ: PerBand<u16> = PerBand {
    ghz2_4: 40,
    ghz5: 160,
};

const EMBEDDED_JSON: &str = include_str!("../data/routers.json");

/// Errors of the router database.
#[derive(Debug, Error)]
pub enum RouterDbError {
    /// Reading, writing or parsing the file failed.
    #[error(transparent)]
    File(#[from] PersistError),
    /// The database was written by a newer app.
    #[error("router database version {found} is newer than the supported {supported}")]
    FutureVersion {
        /// Version in the file.
        found: u32,
        /// Highest supported.
        supported: u32,
    },
    /// A new entry is not acceptable.
    #[error("invalid router entry: {0}")]
    InvalidEntry(String),
    /// The id is already used by the built-in or the user database.
    #[error("a router with id `{0}` already exists")]
    DuplicateId(String),
    /// No user entry with that id.
    #[error("no user router with id `{0}`")]
    NotFound(String),
    /// The user database file could not be read at startup; it is left untouched, so changing
    /// it is refused to avoid overwriting data the user may want to recover.
    #[error("the user router database could not be read and was left untouched")]
    UserDbUnreadable,
    /// There is no configuration folder on this system.
    #[error("no configuration folder is available on this system")]
    NoConfigDir,
}

/// An entry that was discarded while loading.
#[derive(Debug, Clone, PartialEq)]
pub struct DbWarning {
    /// Position of the entry in the file, `None` for file-level problems.
    pub index: Option<usize>,
    /// Entry id, when readable.
    pub id: Option<String>,
    /// Why it was discarded.
    pub reason: String,
}

impl fmt::Display for DbWarning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (self.index, &self.id) {
            (Some(i), Some(id)) => write!(f, "router #{i} (`{id}`) discarded: {}", self.reason),
            (Some(i), None) => write!(f, "router #{i} discarded: {}", self.reason),
            _ => write!(f, "{}", self.reason),
        }
    }
}

/// A catalogue entry: what the user picks from the list. Placing a router copies it into a
/// [`RouterSpec`] ([`RouterEntry::to_spec`]).
#[derive(Debug, Clone, PartialEq)]
pub struct RouterEntry {
    /// Unique id.
    pub id: String,
    /// Manufacturer (free text; `Generic` for the built-in profiles).
    pub vendor: String,
    /// Model name.
    pub model: String,
    /// Highest supported standard.
    pub standard: WifiStandard,
    /// Antenna count, `1..=16`.
    pub antennas: u8,
    /// TX power per band, `(0, 36]` dBm.
    pub tx_power_dbm: PerBand<f64>,
    /// Antenna gain (both bands), `[0, 15]` dBi.
    pub antenna_gain_dbi: f64,
    /// Channel width per band.
    pub channel_width_mhz: PerBand<u16>,
}

impl RouterEntry {
    /// Checks every field; the error text says what is wrong.
    pub fn check(&self) -> Result<(), String> {
        if self.id.trim().is_empty() {
            return Err("`id` is empty".into());
        }
        if self.model.trim().is_empty() {
            return Err("`model` is empty".into());
        }
        for (name, v) in [
            ("tx_power_dbm.ghz_2_4", self.tx_power_dbm.ghz2_4),
            ("tx_power_dbm.ghz_5", self.tx_power_dbm.ghz5),
        ] {
            if !(v.is_finite() && v > 0.0 && v <= 36.0) {
                return Err(format!(
                    "`{name}` must be greater than 0 and at most 36 (found {v})"
                ));
            }
        }
        if !(self.antenna_gain_dbi.is_finite() && (0.0..=15.0).contains(&self.antenna_gain_dbi)) {
            return Err(format!(
                "`antenna_gain_dbi` must be between 0 and 15 (found {})",
                self.antenna_gain_dbi
            ));
        }
        if !(1..=16).contains(&self.antennas) {
            return Err(format!(
                "`antennas` must be between 1 and 16 (found {})",
                self.antennas
            ));
        }
        self.to_spec().validate().map_err(|e| e.to_string())
    }

    /// Spec snapshot to store in a placed router (omnidirectional pattern).
    pub fn to_spec(&self) -> RouterSpec {
        RouterSpec {
            id: self.id.clone(),
            vendor: self.vendor.clone(),
            model: self.model.clone(),
            standard: self.standard,
            antennas: self.antennas,
            tx_power_dbm: self.tx_power_dbm,
            antenna_gain_dbi: PerBand::splat(self.antenna_gain_dbi),
            channel_width_mhz: self.channel_width_mhz,
            pattern: AntennaPattern::Omni,
        }
    }
}

/// Entry as read from a file: every field optional so that a missing one is reported by name.
#[derive(Deserialize)]
struct RawEntry {
    id: Option<String>,
    vendor: Option<String>,
    model: Option<String>,
    standard: Option<String>,
    antennas: Option<u64>,
    tx_power_dbm: Option<RawBands<f64>>,
    antenna_gain_dbi: Option<f64>,
    channel_width_mhz: Option<RawBands<u16>>,
}

#[derive(Deserialize)]
struct RawBands<T> {
    ghz_2_4: Option<T>,
    ghz_5: Option<T>,
}

fn require<T>(v: Option<T>, name: &str) -> Result<T, String> {
    v.ok_or_else(|| format!("missing `{name}`"))
}

fn parse_standard(s: &str) -> Result<WifiStandard, String> {
    match s.trim().to_ascii_lowercase().as_str() {
        "n" => Ok(WifiStandard::N),
        "ac" => Ok(WifiStandard::Ac),
        "ax" => Ok(WifiStandard::Ax),
        "be" => Ok(WifiStandard::Be),
        other => Err(format!(
            "unknown `standard` \"{other}\" (use n, ac, ax or be)"
        )),
    }
}

fn parse_entry(v: &Value) -> Result<RouterEntry, String> {
    let raw: RawEntry = serde_json::from_value(v.clone()).map_err(|e| e.to_string())?;
    let tx = require(raw.tx_power_dbm, "tx_power_dbm")?;
    let antennas = require(raw.antennas, "antennas")?;
    let widths = match raw.channel_width_mhz {
        Some(w) => PerBand {
            ghz2_4: w.ghz_2_4.unwrap_or(DEFAULT_WIDTH_MHZ.ghz2_4),
            ghz5: w.ghz_5.unwrap_or(DEFAULT_WIDTH_MHZ.ghz5),
        },
        None => DEFAULT_WIDTH_MHZ,
    };
    let entry = RouterEntry {
        id: require(raw.id, "id")?,
        vendor: raw.vendor.unwrap_or_else(|| "Unknown".into()),
        model: require(raw.model, "model")?,
        standard: parse_standard(&require(raw.standard, "standard")?)?,
        antennas: u8::try_from(antennas)
            .map_err(|_| format!("`antennas` is too large (found {antennas})"))?,
        tx_power_dbm: PerBand {
            ghz2_4: require(tx.ghz_2_4, "tx_power_dbm.ghz_2_4")?,
            ghz5: require(tx.ghz_5, "tx_power_dbm.ghz_5")?,
        },
        antenna_gain_dbi: require(raw.antenna_gain_dbi, "antenna_gain_dbi")?,
        channel_width_mhz: widths,
    };
    entry.check()?;
    Ok(entry)
}

/// A set of router entries with the file version.
#[derive(Debug, Clone, PartialEq)]
pub struct RouterDb {
    /// Format version of the file.
    pub db_version: u32,
    /// Valid entries, in file order, with unique ids.
    pub routers: Vec<RouterEntry>,
}

impl RouterDb {
    /// Empty database of the current version.
    pub fn empty() -> Self {
        Self {
            db_version: SUPPORTED_DB_VERSION,
            routers: Vec::new(),
        }
    }

    /// Entry by id.
    pub fn get(&self, id: &str) -> Option<&RouterEntry> {
        self.routers.iter().find(|r| r.id == id)
    }

    /// Parses a database. Invalid entries and ids in `reserved` (or repeated) are discarded
    /// with a warning; file-level problems are errors.
    pub fn parse(
        text: &str,
        reserved_ids: &HashSet<String>,
    ) -> Result<(Self, Vec<DbWarning>), RouterDbError> {
        let root: Value =
            serde_json::from_str(text).map_err(|e| PersistError::Corrupt(e.to_string()))?;
        let version = root
            .get("db_version")
            .and_then(Value::as_u64)
            .and_then(|n| u32::try_from(n).ok())
            .ok_or_else(|| PersistError::Corrupt("missing or invalid `db_version`".into()))?;
        if version > SUPPORTED_DB_VERSION {
            return Err(RouterDbError::FutureVersion {
                found: version,
                supported: SUPPORTED_DB_VERSION,
            });
        }
        let items = root
            .get("routers")
            .and_then(Value::as_array)
            .ok_or_else(|| PersistError::Corrupt("missing list `routers`".into()))?;

        let mut db = Self {
            db_version: version,
            routers: Vec::new(),
        };
        let mut warnings = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        for (index, item) in items.iter().enumerate() {
            let id = item.get("id").and_then(Value::as_str).map(str::to_owned);
            let outcome = parse_entry(item).and_then(|e| {
                if reserved_ids.contains(&e.id) {
                    Err(format!("id `{}` belongs to the built-in database", e.id))
                } else if !seen.insert(e.id.clone()) {
                    Err(format!("id `{}` is repeated", e.id))
                } else {
                    Ok(e)
                }
            });
            match outcome {
                Ok(entry) => db.routers.push(entry),
                Err(reason) => warnings.push(DbWarning {
                    index: Some(index),
                    id,
                    reason,
                }),
            }
        }
        Ok((db, warnings))
    }

    /// Serialises to the file format (pretty JSON).
    pub fn to_json(&self) -> Result<String, RouterDbError> {
        #[derive(Serialize)]
        struct OutEntry<'a> {
            id: &'a str,
            vendor: &'a str,
            model: &'a str,
            standard: StandardV1,
            antennas: u8,
            tx_power_dbm: PerBandV1<f64>,
            antenna_gain_dbi: f64,
            channel_width_mhz: PerBandV1<u16>,
        }
        #[derive(Serialize)]
        struct OutDb<'a> {
            db_version: u32,
            routers: Vec<OutEntry<'a>>,
        }
        let out = OutDb {
            db_version: self.db_version,
            routers: self
                .routers
                .iter()
                .map(|r| OutEntry {
                    id: &r.id,
                    vendor: &r.vendor,
                    model: &r.model,
                    standard: r.standard.into(),
                    antennas: r.antennas,
                    tx_power_dbm: r.tx_power_dbm.into(),
                    antenna_gain_dbi: r.antenna_gain_dbi,
                    channel_width_mhz: r.channel_width_mhz.into(),
                })
                .collect(),
        };
        serde_json::to_string_pretty(&out)
            .map_err(|e| RouterDbError::File(PersistError::Corrupt(e.to_string())))
    }
}

/// Where the user database lives: `<config dir>/user_routers.json`.
pub fn default_user_db_path() -> Option<PathBuf> {
    ProjectDirs::from("", "", "WaveMapRF").map(|d| d.config_dir().join("user_routers.json"))
}

/// Built-in database plus user database.
#[derive(Debug, Clone)]
pub struct RouterCatalog {
    builtin: RouterDb,
    user: RouterDb,
    user_path: Option<PathBuf>,
    user_unreadable: bool,
}

impl RouterCatalog {
    /// Loads the embedded database and, if `user_path` is given and exists, the user one.
    /// A missing user file is normal (empty database). Any problem is returned as warnings so
    /// the app always starts with at least the built-in routers.
    pub fn load(user_path: Option<PathBuf>) -> (Self, Vec<DbWarning>) {
        let mut warnings = Vec::new();
        let builtin = match RouterDb::parse(EMBEDDED_JSON, &HashSet::new()) {
            Ok((db, w)) => {
                warnings.extend(w);
                db
            }
            Err(e) => {
                warnings.push(DbWarning {
                    index: None,
                    id: None,
                    reason: format!("built-in router database unusable: {e}"),
                });
                RouterDb::empty()
            }
        };
        let reserved: HashSet<String> = builtin.routers.iter().map(|r| r.id.clone()).collect();
        let mut user = RouterDb::empty();
        let mut user_unreadable = false;
        if let Some(path) = &user_path
            && path.exists()
        {
            match read_text_limited(path, MAX_DB_BYTES)
                .map_err(RouterDbError::from)
                .and_then(|t| RouterDb::parse(&t, &reserved))
            {
                Ok((db, w)) => {
                    user = db;
                    warnings.extend(w);
                }
                Err(e) => {
                    user_unreadable = true;
                    warnings.push(DbWarning {
                        index: None,
                        id: None,
                        reason: format!("user router database ignored: {e}"),
                    });
                }
            }
        }
        (
            Self {
                builtin,
                user,
                user_path,
                user_unreadable,
            },
            warnings,
        )
    }

    /// Built-in entries.
    pub fn builtin(&self) -> &[RouterEntry] {
        &self.builtin.routers
    }

    /// User entries.
    pub fn user(&self) -> &[RouterEntry] {
        &self.user.routers
    }

    /// Version of the built-in database.
    pub fn builtin_version(&self) -> u32 {
        self.builtin.db_version
    }

    /// All entries: built-in first, then user.
    pub fn all(&self) -> impl Iterator<Item = &RouterEntry> {
        self.builtin.routers.iter().chain(self.user.routers.iter())
    }

    /// Entry by id in either database.
    pub fn find(&self, id: &str) -> Option<&RouterEntry> {
        self.all().find(|r| r.id == id)
    }

    fn save_user(&self) -> Result<(), RouterDbError> {
        let path = self
            .user_path
            .as_deref()
            .ok_or(RouterDbError::NoConfigDir)?;
        let json = self.user.to_json()?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| PersistError::Io {
                op: "create",
                path: dir.to_owned(),
                source: e,
            })?;
        }
        write_atomic_with(path, |f| std::io::Write::write_all(f, json.as_bytes()))?;
        Ok(())
    }

    /// Adds a user entry and saves the user database. Nothing changes on error.
    pub fn add_user(&mut self, entry: RouterEntry) -> Result<(), RouterDbError> {
        if self.user_unreadable {
            return Err(RouterDbError::UserDbUnreadable);
        }
        entry.check().map_err(RouterDbError::InvalidEntry)?;
        if self.find(&entry.id).is_some() {
            return Err(RouterDbError::DuplicateId(entry.id));
        }
        self.user.routers.push(entry);
        if let Err(e) = self.save_user() {
            self.user.routers.pop();
            return Err(e);
        }
        Ok(())
    }

    /// Removes a user entry and saves the user database. Built-in entries cannot be removed.
    pub fn remove_user(&mut self, id: &str) -> Result<(), RouterDbError> {
        if self.user_unreadable {
            return Err(RouterDbError::UserDbUnreadable);
        }
        let pos = self
            .user
            .routers
            .iter()
            .position(|r| r.id == id)
            .ok_or_else(|| RouterDbError::NotFound(id.to_owned()))?;
        let removed = self.user.routers.remove(pos);
        if let Err(e) = self.save_user() {
            self.user.routers.insert(pos, removed);
            return Err(e);
        }
        Ok(())
    }

    /// Path of the user database, if any.
    pub fn user_path(&self) -> Option<&Path> {
        self.user_path.as_deref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: &str) -> RouterEntry {
        RouterEntry {
            id: id.into(),
            vendor: "Me".into(),
            model: "Mine".into(),
            standard: WifiStandard::Ax,
            antennas: 4,
            tx_power_dbm: PerBand {
                ghz2_4: 20.0,
                ghz5: 23.0,
            },
            antenna_gain_dbi: 3.0,
            channel_width_mhz: DEFAULT_WIDTH_MHZ,
        }
    }

    #[test]
    fn embedded_db_loads_without_warnings() {
        let (cat, warnings) = RouterCatalog::load(None);
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(cat.builtin_version(), 1);
        assert_eq!(cat.builtin().len(), 5);
        assert!(cat.builtin().iter().all(|r| r.check().is_ok()));
    }

    #[test]
    fn entry_round_trips_through_json() {
        let db = RouterDb {
            db_version: 1,
            routers: vec![entry("a"), entry("b")],
        };
        let (back, w) = RouterDb::parse(&db.to_json().unwrap(), &HashSet::new()).unwrap();
        assert!(w.is_empty());
        assert_eq!(db, back);
    }

    #[test]
    fn to_spec_is_valid_and_omni() {
        let s = entry("a").to_spec();
        assert!(s.validate().is_ok());
        assert_eq!(s.pattern, AntennaPattern::Omni);
    }

    #[test]
    fn check_rejects_out_of_range_fields() {
        let mut e = entry("a");
        e.tx_power_dbm.ghz5 = 0.0;
        assert!(e.check().is_err());
        let mut e = entry("a");
        e.tx_power_dbm.ghz2_4 = 37.0;
        assert!(e.check().is_err());
        let mut e = entry("a");
        e.antenna_gain_dbi = 16.0;
        assert!(e.check().is_err());
        let mut e = entry("a");
        e.antennas = 0;
        assert!(e.check().is_err());
        let mut e = entry("a");
        e.id = "  ".into();
        assert!(e.check().is_err());
    }
}
