//! App preferences (language, advanced mode) stored in the configuration folder.

use std::io::Write;
use std::path::{Path, PathBuf};

use directories::ProjectDirs;
use serde::{Deserialize, Serialize};

use crate::persistence::{PersistError, read_text_limited, write_atomic_with};

/// Current version of the preferences file.
pub const PREFS_SCHEMA_VERSION: u32 = 1;
const MAX_PREFS_BYTES: u64 = 64 * 1024;

fn default_version() -> u32 {
    PREFS_SCHEMA_VERSION
}

/// User preferences. Unknown or missing fields fall back to defaults.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Preferences {
    /// File format version.
    #[serde(default = "default_version")]
    pub schema_version: u32,
    /// Language code (`it` / `en`); `None` = detect from the system.
    #[serde(default)]
    pub lang: Option<String>,
    /// Show the advanced (RF) parameters.
    #[serde(default)]
    pub advanced_mode: bool,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            schema_version: PREFS_SCHEMA_VERSION,
            lang: None,
            advanced_mode: false,
        }
    }
}

/// `<config dir>/preferences.json`.
pub fn default_prefs_path() -> Option<PathBuf> {
    ProjectDirs::from("", "", "WaveMapRF").map(|d| d.config_dir().join("preferences.json"))
}

impl Preferences {
    /// Loads preferences; a missing file gives the defaults. A damaged or newer file is an
    /// error, so the caller can tell the user instead of silently resetting.
    pub fn load(path: &Path) -> Result<Self, PersistError> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let text = read_text_limited(path, MAX_PREFS_BYTES)?;
        let prefs: Self =
            serde_json::from_str(&text).map_err(|e| PersistError::Corrupt(e.to_string()))?;
        if prefs.schema_version > PREFS_SCHEMA_VERSION {
            return Err(PersistError::FutureVersion {
                found: prefs.schema_version,
                supported: PREFS_SCHEMA_VERSION,
            });
        }
        Ok(prefs)
    }

    /// Saves atomically, creating the folder if needed.
    pub fn save(&self, path: &Path) -> Result<(), PersistError> {
        let json =
            serde_json::to_string_pretty(self).map_err(|e| PersistError::Corrupt(e.to_string()))?;
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir).map_err(|e| PersistError::Io {
                op: "create",
                path: dir.to_owned(),
                source: e,
            })?;
        }
        write_atomic_with(path, |f| f.write_all(json.as_bytes()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("wavemap-prefs-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn missing_file_gives_defaults_and_round_trip_works() {
        let dir = tmp("rt");
        let path = dir.join("sub").join("preferences.json");
        assert_eq!(Preferences::load(&path).unwrap(), Preferences::default());
        let p = Preferences {
            lang: Some("en".into()),
            advanced_mode: true,
            ..Preferences::default()
        };
        p.save(&path).unwrap();
        assert_eq!(Preferences::load(&path).unwrap(), p);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn damaged_and_future_files_are_errors() {
        let dir = tmp("bad");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("p.json");
        std::fs::write(&path, "{ not json").unwrap();
        assert!(matches!(
            Preferences::load(&path),
            Err(PersistError::Corrupt(_))
        ));
        std::fs::write(&path, r#"{"schema_version": 9}"#).unwrap();
        assert!(matches!(
            Preferences::load(&path),
            Err(PersistError::FutureVersion { .. })
        ));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
