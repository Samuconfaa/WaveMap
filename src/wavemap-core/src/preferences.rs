//! App preferences (language, theme, advanced mode) stored in the configuration folder.
//!
//! Versions: v1 had `lang` and `advanced_mode`; v2 adds `theme`. A v1 file is migrated on load
//! (the theme starts at [`Theme::System`]) and written back as v2 on the next save.

use std::io::Write;
use std::path::{Path, PathBuf};

use directories::ProjectDirs;
use serde::{Deserialize, Serialize};

use crate::persistence::{PersistError, read_text_limited, write_atomic_with};

/// Current version of the preferences file.
pub const PREFS_SCHEMA_VERSION: u32 = 2;
const MAX_PREFS_BYTES: u64 = 64 * 1024;

fn default_version() -> u32 {
    PREFS_SCHEMA_VERSION
}

/// Colour theme of the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    /// Follow the operating system.
    #[default]
    System,
    /// Light theme.
    Light,
    /// Dark theme.
    Dark,
}

impl Theme {
    /// Every theme, in menu order.
    pub const ALL: [Self; 3] = [Self::System, Self::Light, Self::Dark];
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
    /// Colour theme (v2).
    #[serde(default)]
    pub theme: Theme,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            schema_version: PREFS_SCHEMA_VERSION,
            lang: None,
            advanced_mode: false,
            theme: Theme::System,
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
        Ok(prefs.migrated())
    }

    /// Brings an older file up to the current version. v1 -> v2: no `theme` field, which serde
    /// already filled with the default; only the version changes.
    fn migrated(mut self) -> Self {
        if self.schema_version < 2 {
            self.schema_version = 2;
            self.theme = Theme::System;
        }
        self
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
            theme: Theme::Dark,
            ..Preferences::default()
        };
        p.save(&path).unwrap();
        assert_eq!(Preferences::load(&path).unwrap(), p);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn t72_v1_file_is_migrated_and_keeps_the_language() {
        let dir = tmp("v1");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("p.json");
        std::fs::write(
            &path,
            r#"{"schema_version": 1, "lang": "en", "advanced_mode": true}"#,
        )
        .unwrap();
        let p = Preferences::load(&path).unwrap();
        assert_eq!(p.schema_version, PREFS_SCHEMA_VERSION);
        assert_eq!(p.lang.as_deref(), Some("en"));
        assert!(p.advanced_mode);
        assert_eq!(p.theme, Theme::System);
        // Saved back as v2 with the theme.
        let p2 = Preferences {
            theme: Theme::Light,
            ..p
        };
        p2.save(&path).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("\"theme\": \"light\"") && text.contains("\"schema_version\": 2"));
        assert_eq!(Preferences::load(&path).unwrap(), p2);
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
