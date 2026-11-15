//! Project persistence: JSON with `schema_version`, atomic writes, size limit, clear errors.
//!
//! Loading pipeline: size check -> parse to `serde_json::Value` -> [`migrate`] to the latest
//! schema -> deserialise the [`schema_v1`] DTO -> convert to the domain model ->
//! [`Project::check_integrity`] (finite values, ranges, unique ids, valid references).
//! Saving runs the integrity check first, so a corrupt in-memory project is never written
//! (`serde_json` would silently turn NaN into `null`).

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use thiserror::Error;

use crate::error::CoreError;
use crate::model::Project;

pub mod migrate;
pub mod schema_v1;

pub use schema_v1::SCHEMA_VERSION;

/// Largest project file accepted (50 MB, see `docs/api-notes.md`).
pub const MAX_PROJECT_BYTES: u64 = 50 * 1024 * 1024;

/// Errors of loading and saving files.
#[derive(Debug, Error)]
pub enum PersistError {
    /// An I/O operation failed (missing file, permissions, full disk...).
    #[error("cannot {op} `{}`: {source}", path.display())]
    Io {
        /// What was being attempted (`read`, `write`, `replace`...).
        op: &'static str,
        /// File involved.
        path: PathBuf,
        /// OS error.
        source: io::Error,
    },
    /// The file is larger than the accepted maximum.
    #[error("file is too large ({size_bytes} bytes, maximum {max_bytes})")]
    TooLarge {
        /// Size found.
        size_bytes: u64,
        /// Maximum accepted.
        max_bytes: u64,
    },
    /// The file is not valid JSON or does not match the expected structure.
    #[error("the file is damaged or has an unexpected structure: {0}")]
    Corrupt(String),
    /// The file has no `schema_version`.
    #[error("the file has no `schema_version`: it is not a WaveMap RF project")]
    MissingVersion,
    /// The file was written by a newer app.
    #[error(
        "the file uses schema version {found} but this app supports up to {supported}: \
         update WaveMap RF to open it"
    )]
    FutureVersion {
        /// Version found in the file.
        found: u32,
        /// Highest version supported.
        supported: u32,
    },
    /// A migration step failed.
    #[error("cannot migrate the file from schema version {from}: {reason}")]
    Migration {
        /// Version being migrated.
        from: u32,
        /// What went wrong.
        reason: String,
    },
    /// The content is well formed but not acceptable (non-finite number, out of range, bad
    /// reference...).
    #[error("the project contains an invalid value: {0}")]
    Invalid(#[from] CoreError),
}

impl PersistError {
    /// i18n key of the user-facing message (translations arrive with the UI, it-04).
    pub fn i18n_key(&self) -> &'static str {
        match self {
            PersistError::Io { .. } => "persist.io",
            PersistError::TooLarge { .. } => "persist.too_large",
            PersistError::Corrupt(_) => "persist.corrupt",
            PersistError::MissingVersion => "persist.missing_version",
            PersistError::FutureVersion { .. } => "persist.future_version",
            PersistError::Migration { .. } => "persist.migration",
            PersistError::Invalid(_) => "persist.invalid",
        }
    }
}

pub(crate) fn io_err(op: &'static str, path: &Path, source: io::Error) -> PersistError {
    PersistError::Io {
        op,
        path: path.to_owned(),
        source,
    }
}

/// Serialises a project to pretty-printed JSON (latest schema).
pub fn project_to_json(project: &Project) -> Result<String, PersistError> {
    project.check_integrity()?;
    let dto = schema_v1::ProjectFileV1::from(project);
    serde_json::to_string_pretty(&dto).map_err(|e| PersistError::Corrupt(e.to_string()))
}

/// Parses a project from JSON text, migrating old schemas in memory.
pub fn project_from_json(text: &str) -> Result<Project, PersistError> {
    let size = text.len() as u64;
    if size > MAX_PROJECT_BYTES {
        return Err(PersistError::TooLarge {
            size_bytes: size,
            max_bytes: MAX_PROJECT_BYTES,
        });
    }
    let value: serde_json::Value =
        serde_json::from_str(text).map_err(|e| PersistError::Corrupt(e.to_string()))?;
    let value = migrate::migrate_to_latest(value)?;
    let dto: schema_v1::ProjectFileV1 =
        serde_json::from_value(value).map_err(|e| PersistError::Corrupt(e.to_string()))?;
    Ok(Project::try_from(dto)?)
}

/// Reads a whole file as UTF-8 text, refusing files above `max_bytes` (the read itself is
/// capped, so a file growing under our feet cannot exhaust memory).
pub(crate) fn read_text_limited(path: &Path, max_bytes: u64) -> Result<String, PersistError> {
    let file = File::open(path).map_err(|e| io_err("open", path, e))?;
    let mut buf = Vec::new();
    file.take(max_bytes + 1)
        .read_to_end(&mut buf)
        .map_err(|e| io_err("read", path, e))?;
    if buf.len() as u64 > max_bytes {
        return Err(PersistError::TooLarge {
            size_bytes: buf.len() as u64,
            max_bytes,
        });
    }
    String::from_utf8(buf).map_err(|_| PersistError::Corrupt("the file is not valid UTF-8".into()))
}

/// Loads a project file.
pub fn load_project(path: &Path) -> Result<Project, PersistError> {
    project_from_json(&read_text_limited(path, MAX_PROJECT_BYTES)?)
}

/// Saves a project atomically (see [`write_atomic_with`]).
pub fn save_project(project: &Project, path: &Path) -> Result<(), PersistError> {
    let json = project_to_json(project)?;
    write_atomic_with(path, |f| f.write_all(json.as_bytes()))
}

/// Writes `path` atomically: the data goes to a temporary file **in the same directory** (same
/// file system, so the rename cannot degrade to a copy), is flushed to disk with `sync_all`, and
/// then replaces the destination with a rename. If anything fails the temporary file is removed
/// and the previous content of `path` is untouched (EC-13). `std::fs::rename` replaces an
/// existing destination on Windows as well.
pub(crate) fn write_atomic_with<F>(path: &Path, write: F) -> Result<(), PersistError>
where
    F: FnOnce(&mut File) -> io::Result<()>,
{
    let name = path.file_name().ok_or_else(|| {
        io_err(
            "write",
            path,
            io::Error::new(io::ErrorKind::InvalidInput, "path has no file name"),
        )
    })?;
    let dir = match path.parent() {
        Some(d) if !d.as_os_str().is_empty() => d,
        _ => Path::new("."),
    };
    let mut tmp_name = std::ffi::OsString::from(".");
    tmp_name.push(name);
    tmp_name.push(format!(".{}.tmp", std::process::id()));
    let tmp = dir.join(tmp_name);

    let written = (|| {
        let mut f = File::create(&tmp)?;
        write(&mut f)?;
        f.sync_all()
    })();
    if let Err(e) = written {
        let _ = fs::remove_file(&tmp);
        return Err(io_err("write", &tmp, e));
    }
    if let Err(e) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(io_err("replace", path, e));
    }
    // Persist the rename itself (directory entry). Not possible on Windows: ignore failures.
    #[cfg(unix)]
    if let Ok(d) = File::open(dir) {
        let _ = d.sync_all();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::apartment_2br;

    #[test]
    fn json_round_trip_is_identical() {
        let prj = apartment_2br();
        let back = project_from_json(&project_to_json(&prj).unwrap()).unwrap();
        assert_eq!(prj, back);
    }

    #[test]
    fn written_file_has_schema_version_and_snake_case_names() {
        let json = project_to_json(&apartment_2br()).unwrap();
        assert!(json.contains("\"schema_version\": 1"));
        assert!(json.contains("\"reinforced_concrete\""));
        assert!(json.contains("\"ghz_2_4\""));
    }

    #[test]
    fn non_finite_project_is_not_written() {
        let mut prj = apartment_2br();
        prj.floors[0].walls[0].thickness_cm = f64::NAN;
        assert!(matches!(
            project_to_json(&prj),
            Err(PersistError::Invalid(_))
        ));
    }

    fn tmp_dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("wavemap-atomic-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    /// T45: a write that fails half way leaves the previous file intact and no temp file behind.
    #[test]
    fn t45_failed_atomic_write_keeps_previous_content() {
        let dir = tmp_dir("fail");
        let path = dir.join("p.json");
        fs::write(&path, "previous").unwrap();
        let err = write_atomic_with(&path, |f| {
            f.write_all(b"partial")?;
            Err(io::Error::other("disk full (simulated)"))
        })
        .unwrap_err();
        assert!(matches!(err, PersistError::Io { .. }));
        assert!(err.to_string().contains("disk full"));
        assert_eq!(fs::read_to_string(&path).unwrap(), "previous");
        assert_eq!(
            fs::read_dir(&dir).unwrap().count(),
            1,
            "temp file left behind"
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    /// Replacing an existing file works (the Windows rename case, exercised on every OS in CI).
    #[test]
    fn atomic_write_replaces_existing_file() {
        let dir = tmp_dir("replace");
        let path = dir.join("p.json");
        write_atomic_with(&path, |f| f.write_all(b"one")).unwrap();
        write_atomic_with(&path, |f| f.write_all(b"two")).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "two");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn oversized_text_is_rejected() {
        // Cheap check of the guard without allocating 50 MB: use the limited reader directly.
        let dir = std::env::temp_dir().join(format!("wavemap-limit-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let p = dir.join("big.json");
        fs::write(&p, vec![b' '; 2048]).unwrap();
        assert!(matches!(
            read_text_limited(&p, 1024),
            Err(PersistError::TooLarge { .. })
        ));
        fs::remove_dir_all(&dir).unwrap();
    }
}
