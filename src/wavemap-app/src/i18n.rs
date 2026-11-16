//! Minimal i18n: JSON tables embedded in the binary, `t(key)` lookup.
//!
//! Language: the saved preference, else the system locale if Italian/English, else Italian.

use std::collections::HashMap;
use std::sync::{OnceLock, RwLock};

const IT_JSON: &str = include_str!("../assets/i18n/it.json");
const EN_JSON: &str = include_str!("../assets/i18n/en.json");

/// Supported UI languages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    It,
    En,
}

impl Lang {
    /// Every language, in menu order.
    pub const ALL: [Self; 2] = [Self::It, Self::En];

    /// Two-letter code saved in the preferences.
    pub fn code(self) -> &'static str {
        match self {
            Self::It => "it",
            Self::En => "en",
        }
    }

    /// Name of the language in itself (never translated, so it can always be found).
    pub fn native_name(self) -> &'static str {
        match self {
            Self::It => "Italiano",
            Self::En => "English",
        }
    }

    /// Language from a locale string such as `en_US.UTF-8` or `it-IT`; `None` if unsupported.
    pub fn from_locale(locale: &str) -> Option<Self> {
        let code = locale.trim().get(..2)?.to_ascii_lowercase();
        match code.as_str() {
            "it" => Some(Self::It),
            "en" => Some(Self::En),
            _ => None,
        }
    }

    /// Detects the system language from the usual environment variables; Italian if unknown.
    pub fn detect() -> Self {
        ["LC_ALL", "LC_MESSAGES", "LANG"]
            .iter()
            .filter_map(|v| std::env::var(v).ok())
            .find_map(|v| Self::from_locale(&v))
            .unwrap_or(Self::It)
    }
}

type Table = HashMap<String, String>;

struct Tables {
    it: Table,
    en: Table,
}

fn tables() -> &'static Tables {
    static TABLES: OnceLock<Tables> = OnceLock::new();
    TABLES.get_or_init(|| Tables {
        // Embedded files are checked by the `embedded_tables_parse` test.
        it: serde_json::from_str(IT_JSON).unwrap_or_default(),
        en: serde_json::from_str(EN_JSON).unwrap_or_default(),
    })
}

fn current() -> &'static RwLock<Lang> {
    static CURRENT: OnceLock<RwLock<Lang>> = OnceLock::new();
    CURRENT.get_or_init(|| RwLock::new(Lang::detect()))
}

/// Sets the active language (menu View -> Language, saved preference).
pub fn set_lang(lang: Lang) {
    if let Ok(mut guard) = current().write() {
        *guard = lang;
    }
}

/// Active language.
pub fn lang() -> Lang {
    current().read().map(|g| *g).unwrap_or(Lang::It)
}

/// Translation for `key`; falls back to Italian, then to the key itself (never silent: a missing
/// key is visible in the UI).
pub fn t(key: &str) -> String {
    let tb = tables();
    let primary = match lang() {
        Lang::It => &tb.it,
        Lang::En => &tb.en,
    };
    primary
        .get(key)
        .or_else(|| tb.it.get(key))
        .cloned()
        .unwrap_or_else(|| key.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_tables_parse() {
        assert!(serde_json::from_str::<Table>(IT_JSON).is_ok());
        assert!(serde_json::from_str::<Table>(EN_JSON).is_ok());
    }

    #[test]
    fn tables_have_same_keys() {
        let tb = tables();
        let mut it: Vec<_> = tb.it.keys().collect();
        let mut en: Vec<_> = tb.en.keys().collect();
        it.sort();
        en.sort();
        assert_eq!(it, en);
        assert!(!it.is_empty());
    }

    /// Every key produced by core enums or the tools exists in both languages.
    #[test]
    fn keys_used_by_enums_are_translated() {
        use wavemap_core::validation::IssueKind;
        let tb = tables();
        let mut keys: Vec<&str> = Vec::new();
        keys.extend(wavemap_core::Material::ALL.iter().map(|m| m.i18n_key()));
        keys.extend(
            [
                IssueKind::WallZeroLength,
                IssueKind::WallInvalidThickness,
                IssueKind::WallFreeEnd,
                IssueKind::WallOverlap,
                IssueKind::OpeningExceedsWall,
                IssueKind::OpeningInvalid,
                IssueKind::RoomDegenerate,
                IssueKind::RoomNotEnclosed,
                IssueKind::RouterOutsideFootprint,
                IssueKind::RouterInsideWall,
                IssueKind::RouterNotInRoom,
                IssueKind::NoRouters,
                IssueKind::InvalidParameter,
            ]
            .map(IssueKind::i18n_key),
        );
        keys.extend(
            [
                wavemap_core::WifiStandard::N,
                wavemap_core::WifiStandard::Ac,
                wavemap_core::WifiStandard::Ax,
                wavemap_core::WifiStandard::Be,
            ]
            .map(crate::ui::panels::routers::standard_key),
        );
        for tool in crate::ui::tools::Tool::ALL {
            keys.push(tool.i18n_key());
            keys.push(tool.hint_key());
        }
        keys.extend([
            "persist.io",
            "persist.too_large",
            "persist.corrupt",
            "persist.missing_version",
            "persist.future_version",
            "persist.migration",
            "persist.invalid",
            "error.invalid_value",
            "router.err.tx_zero",
            "router.err.model_empty",
            "router.power.low",
            "router.power.medium",
            "router.power.high",
            "prop.door",
            "prop.window",
        ]);
        keys.extend(
            [
                wavemap_sim::SimError::Cancelled,
                wavemap_sim::SimError::NoRouters,
                wavemap_sim::SimError::EmptyFloor,
                wavemap_sim::SimError::FloorNotFound,
                wavemap_sim::SimError::GridTooLarge { cells: 0 },
                wavemap_sim::SimError::WorkerLost,
                wavemap_sim::SimError::OverBudget,
            ]
            .iter()
            .map(wavemap_sim::SimError::i18n_key),
        );
        keys.push("sim.err.invalid");
        keys.extend([
            "sim.running.level",
            "sim.running.restarts",
            "sim.quality.full",
            "sim.quality.degraded",
            "sim.quality.grid",
            "sim.quality.reflections",
            "sim.quality.diffraction",
            "sim.quality.restarts",
            "sim.quality.over_budget",
            "sim.quality.hint",
        ]);
        for k in keys {
            assert!(tb.it.contains_key(k), "missing it key {k}");
            assert!(tb.en.contains_key(k), "missing en key {k}");
        }
    }

    /// Every literal key passed to `t("...")` in the app sources exists in both languages.
    #[test]
    fn every_literal_key_in_the_sources_is_translated() {
        fn visit(dir: &std::path::Path, out: &mut Vec<String>) {
            for e in std::fs::read_dir(dir).expect("src dir") {
                let p = e.expect("entry").path();
                if p.is_dir() {
                    visit(&p, out);
                } else if p.extension().is_some_and(|x| x == "rs")
                    // This file's own tests use a made-up key on purpose.
                    && p.file_name().is_some_and(|n| n != "i18n.rs")
                {
                    out.push(std::fs::read_to_string(&p).expect("source"));
                }
            }
        }
        let mut sources = Vec::new();
        visit(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
            &mut sources,
        );
        let tb = tables();
        let mut checked = 0;
        for src in &sources {
            for (i, _) in src.match_indices("t(\"") {
                // Skip identifiers ending in `t`, e.g. `set(` or `get(`.
                let prev = src[..i].chars().next_back();
                if prev.is_some_and(|c| c.is_alphanumeric() || c == '_') {
                    continue;
                }
                let rest = &src[i + 3..];
                let Some(end) = rest.find('"') else { continue };
                let key = &rest[..end];
                let is_key = key.contains('.')
                    && !key.starts_with('.')
                    && key
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_');
                if !is_key {
                    continue;
                }
                assert!(tb.it.contains_key(key), "missing it key {key}");
                assert!(tb.en.contains_key(key), "missing en key {key}");
                checked += 1;
            }
        }
        assert!(checked > 100, "only {checked} keys found");
    }

    /// T64: same keys (above), no empty value and the same `{placeholders}` in both languages.
    #[test]
    fn t64_values_are_filled_and_placeholders_match() {
        fn placeholders(s: &str) -> Vec<&str> {
            let mut out: Vec<&str> = s
                .split('{')
                .skip(1)
                .filter_map(|p| p.split_once('}').map(|(name, _)| name))
                .collect();
            out.sort_unstable();
            out.dedup();
            out
        }
        let tb = tables();
        for (key, it) in &tb.it {
            let en = tb.en.get(key).map(String::as_str).unwrap_or_default();
            assert!(!it.trim().is_empty(), "empty it value for {key}");
            assert!(!en.trim().is_empty(), "empty en value for {key}");
            assert_eq!(placeholders(it), placeholders(en), "placeholders of {key}");
        }
    }

    /// T74: the mean speed is labelled as a theoretical maximum in both languages.
    #[test]
    fn t74_mean_speed_says_theoretical_maximum() {
        let tb = tables();
        let it = tb.it.get("results.stats.mbps").cloned().unwrap_or_default();
        let en = tb.en.get("results.stats.mbps").cloned().unwrap_or_default();
        assert!(it.contains("massimo teorico"), "{it}");
        assert!(en.contains("theoretical maximum"), "{en}");
    }

    /// T64: keys produced by the measurement parser and the calibration.
    #[test]
    fn t64_calibration_enum_keys_are_translated() {
        use wavemap_core::measurements::{MeasurementError, RowProblem};
        let tb = tables();
        let mut keys = vec![
            MeasurementError::Io(String::new()).i18n_key(),
            MeasurementError::Malformed(String::new()).i18n_key(),
            MeasurementError::TooLarge { bytes: 0 }.i18n_key(),
            MeasurementError::TooManyRows.i18n_key(),
            MeasurementError::NotUtf8.i18n_key(),
            MeasurementError::BadHeader.i18n_key(),
            MeasurementError::Empty.i18n_key(),
            wavemap_sim::calibration::objective::Param::Exponent.i18n_key(),
        ];
        keys.extend(
            [
                RowProblem::WrongColumns,
                RowProblem::BadNumber { column: "x" },
                RowProblem::BadBand,
                RowProblem::NoFloor,
                RowProblem::OutsideFloor,
                RowProblem::InsideWall,
                RowProblem::DbmOutOfRange,
            ]
            .iter()
            .map(RowProblem::i18n_key),
        );
        for k in keys {
            assert!(tb.it.contains_key(k), "missing it key {k}");
            assert!(tb.en.contains_key(k), "missing en key {k}");
        }
    }

    #[test]
    fn locale_parsing() {
        assert_eq!(Lang::from_locale("en_US.UTF-8"), Some(Lang::En));
        assert_eq!(Lang::from_locale("it-IT"), Some(Lang::It));
        assert_eq!(Lang::from_locale("de_DE"), None);
        assert_eq!(Lang::from_locale(""), None);
    }

    #[test]
    fn missing_key_returns_key() {
        assert_eq!(t("no.such.key"), "no.such.key");
    }
}
