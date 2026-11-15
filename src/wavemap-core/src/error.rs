//! Base error type of `wavemap-core`.
//!
//! Domain-specific enums (`ValidationError`, `PersistError`, `CsvError`) arrive in later iterations.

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
}
