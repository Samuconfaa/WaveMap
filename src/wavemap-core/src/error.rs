//! Error types of `wavemap-core`.
//!
//! Persistence and CSV error enums arrive in later iterations.

use thiserror::Error;

/// Errors raised by the core library.
#[derive(Debug, Error, PartialEq)]
pub enum CoreError {
    /// A numeric parameter is NaN, infinite or outside its valid range.
    #[error("invalid value for `{name}`: {reason}")]
    InvalidParameter {
        /// Parameter name, including its unit suffix (e.g. `thickness_cm`).
        name: &'static str,
        /// Human-readable reason.
        reason: String,
    },
    /// A parameter failed validation (see [`ValidationError`]).
    #[error(transparent)]
    Validation(#[from] ValidationError),
    /// An entity referenced by id does not exist in the project.
    #[error("{kind} with id {id} not found")]
    NotFound {
        /// Entity kind (`floor`, `wall`, ...).
        kind: &'static str,
        /// Raw id value.
        id: u64,
    },
}

/// A physical or configuration parameter is not acceptable.
#[derive(Debug, Error, PartialEq, Clone)]
pub enum ValidationError {
    /// NaN or infinite value.
    #[error("`{name}` must be a finite number")]
    NotFinite {
        /// Parameter name (with unit suffix).
        name: String,
    },
    /// Value outside the allowed closed interval.
    #[error("`{name}` = {value} is outside the valid range [{min}, {max}]")]
    OutOfRange {
        /// Parameter name (with unit suffix).
        name: String,
        /// Offending value.
        value: f64,
        /// Lower bound (inclusive).
        min: f64,
        /// Upper bound (inclusive).
        max: f64,
    },
    /// A list that must grow does not (entry `index` is not above the previous one).
    #[error("`{name}` must increase: entry {index} is not above the previous one")]
    NotIncreasing {
        /// Parameter name (with unit suffix).
        name: String,
        /// Index of the first offending entry.
        index: usize,
    },
    /// A list is empty or longer than allowed.
    #[error("`{name}` has {len} entries; between 1 and {max} are allowed")]
    BadLength {
        /// Parameter name (with unit suffix).
        name: String,
        /// Number of entries found.
        len: usize,
        /// Maximum number of entries.
        max: usize,
    },
}

/// Checks that `value` is finite and within `[min, max]`.
pub fn check_range(name: &str, value: f64, min: f64, max: f64) -> Result<(), ValidationError> {
    if !value.is_finite() {
        return Err(ValidationError::NotFinite { name: name.into() });
    }
    if value < min || value > max {
        return Err(ValidationError::OutOfRange {
            name: name.into(),
            value,
            min,
            max,
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_parameter_message_names_the_parameter() {
        let err = CoreError::InvalidParameter {
            name: "thickness_cm",
            reason: "must be positive".into(),
        };
        assert_eq!(
            err.to_string(),
            "invalid value for `thickness_cm`: must be positive"
        );
    }

    #[test]
    fn check_range_rejects_nan_and_out_of_range() {
        assert!(check_range("x_db", 1.0, 0.0, 2.0).is_ok());
        assert!(matches!(
            check_range("x_db", f64::NAN, 0.0, 2.0),
            Err(ValidationError::NotFinite { .. })
        ));
        assert!(matches!(
            check_range("x_db", -0.1, 0.0, 2.0),
            Err(ValidationError::OutOfRange { .. })
        ));
    }
}
