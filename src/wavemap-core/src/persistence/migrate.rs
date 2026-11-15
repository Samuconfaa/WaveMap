//! Schema migration chain. Each step is `migrate_vN_to_vN+1`, works on raw JSON and is tested
//! with a fixture of the old version. Files are migrated **in memory**; saving always writes the
//! latest version.
//!
//! Version 0 is a *fictitious* pre-release layout used only to exercise the chain (it-03):
//! `title` instead of `name`, `settings.grid_cm` (integer centimetres) instead of
//! `settings.grid_m`, and no `app_version`.
//!
//! v1 -> v2 (it-10) adds `tables.throughput` with the default throughput table.

use serde_json::{Map, Value, json};

use super::PersistError;
use super::schema::{SCHEMA_VERSION, ThroughputV2};
use crate::throughput_table::ThroughputTable;

/// Reads `schema_version` from a parsed file.
pub fn read_version(v: &Value) -> Result<u32, PersistError> {
    let obj = v
        .as_object()
        .ok_or_else(|| PersistError::Corrupt("the file is not a JSON object".into()))?;
    let raw = obj
        .get("schema_version")
        .ok_or(PersistError::MissingVersion)?;
    raw.as_u64()
        .and_then(|n| u32::try_from(n).ok())
        .ok_or_else(|| PersistError::Corrupt("`schema_version` is not a valid integer".into()))
}

/// Migrates a parsed project file up to [`SCHEMA_VERSION`].
///
/// Errors: [`PersistError::FutureVersion`] for files written by a newer app,
/// [`PersistError::MissingVersion`] / [`PersistError::Corrupt`] for malformed headers.
pub fn migrate_to_latest(mut v: Value) -> Result<Value, PersistError> {
    let found = read_version(&v)?;
    if found > SCHEMA_VERSION {
        return Err(PersistError::FutureVersion {
            found,
            supported: SCHEMA_VERSION,
        });
    }
    for from in found..SCHEMA_VERSION {
        v = match from {
            0 => migrate_v0_to_v1(v)?,
            1 => migrate_v1_to_v2(v)?,
            other => {
                return Err(PersistError::Migration {
                    from: other,
                    reason: "no migration step is defined".into(),
                });
            }
        };
    }
    Ok(v)
}

fn step_err(reason: &str) -> PersistError {
    err_from(0, reason)
}

fn err_from(from: u32, reason: &str) -> PersistError {
    PersistError::Migration {
        from,
        reason: reason.into(),
    }
}

/// v0 -> v1: rename `title` to `name`, convert `settings.grid_cm` to `settings.grid_m`, add
/// `app_version`.
pub fn migrate_v0_to_v1(mut v: Value) -> Result<Value, PersistError> {
    let obj: &mut Map<String, Value> = v
        .as_object_mut()
        .ok_or_else(|| step_err("the file is not a JSON object"))?;
    let title = obj
        .remove("title")
        .ok_or_else(|| step_err("missing field `title`"))?;
    obj.insert("name".into(), title);
    let settings = obj
        .get_mut("settings")
        .and_then(Value::as_object_mut)
        .ok_or_else(|| step_err("missing object `settings`"))?;
    let grid_cm = settings
        .remove("grid_cm")
        .and_then(|g| g.as_f64())
        .ok_or_else(|| step_err("missing number `settings.grid_cm`"))?;
    settings.insert("grid_m".into(), json!(grid_cm / 100.0));
    obj.insert("app_version".into(), json!("0.0.0"));
    obj.insert("schema_version".into(), json!(1));
    Ok(v)
}

/// v1 -> v2: add `tables.throughput` with the default table (files written before it-10 used
/// the built-in table implicitly, so the default keeps their meaning).
pub fn migrate_v1_to_v2(mut v: Value) -> Result<Value, PersistError> {
    let default = serde_json::to_value(ThroughputV2::from(&ThroughputTable::default()))
        .map_err(|e| err_from(1, &e.to_string()))?;
    let obj = v
        .as_object_mut()
        .ok_or_else(|| err_from(1, "the file is not a JSON object"))?;
    let tables = obj
        .get_mut("tables")
        .and_then(Value::as_object_mut)
        .ok_or_else(|| err_from(1, "missing object `tables`"))?;
    tables.insert("throughput".into(), default);
    obj.insert("schema_version".into(), json!(2));
    Ok(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_or_bad_version_is_reported() {
        assert!(matches!(
            migrate_to_latest(json!({})),
            Err(PersistError::MissingVersion)
        ));
        assert!(matches!(
            migrate_to_latest(json!({"schema_version": "one"})),
            Err(PersistError::Corrupt(_))
        ));
        assert!(matches!(
            migrate_to_latest(json!([1, 2])),
            Err(PersistError::Corrupt(_))
        ));
    }

    #[test]
    fn future_version_is_rejected_with_both_numbers() {
        let err = migrate_to_latest(json!({"schema_version": 99})).unwrap_err();
        match err {
            PersistError::FutureVersion { found, supported } => {
                assert_eq!((found, supported), (99, SCHEMA_VERSION));
            }
            other => panic!("unexpected error: {other}"),
        }
    }

    #[test]
    fn v0_step_renames_and_converts() {
        let old = json!({
            "schema_version": 0, "title": "X", "settings": {"grid_cm": 25}
        });
        let new = migrate_v0_to_v1(old).unwrap();
        assert_eq!(new["schema_version"], 1);
        assert_eq!(new["name"], "X");
        assert_eq!(new["settings"]["grid_m"], 0.25);
        assert!(new.get("title").is_none());
        assert!(new["settings"].get("grid_cm").is_none());
    }

    #[test]
    fn v0_step_fails_clearly_on_missing_fields() {
        let err = migrate_to_latest(json!({"schema_version": 0})).unwrap_err();
        assert!(err.to_string().contains("title"), "{err}");
    }

    #[test]
    fn v1_step_adds_the_default_throughput_table() {
        let old = json!({"schema_version": 1, "tables": {"attenuation_db_per_cm": {}}});
        let new = migrate_to_latest(old).unwrap();
        assert_eq!(new["schema_version"], 2);
        let t: ThroughputV2 = serde_json::from_value(new["tables"]["throughput"].clone()).unwrap();
        assert_eq!(ThroughputTable::from(t), ThroughputTable::default());
        assert!(new["tables"].get("attenuation_db_per_cm").is_some());
    }

    #[test]
    fn v1_step_fails_clearly_without_tables() {
        let err = migrate_to_latest(json!({"schema_version": 1})).unwrap_err();
        assert!(
            matches!(err, PersistError::Migration { from: 1, .. })
                && err.to_string().contains("tables"),
            "{err}"
        );
    }
}
