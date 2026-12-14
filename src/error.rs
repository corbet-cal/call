//! The one error type every interface answers with.

use std::fmt;

/// Why an operation was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// The named thing does not exist.
    NotFound(String),
    /// The input breaks a rule of the contract.
    Invalid(String),
    /// The input is valid but collides with the current state (a taken
    /// time, a stale sequence, a move a state does not allow).
    Conflict(String),
    /// The implementation cannot answer now (the product is down, a zone
    /// it does not know the rules of).
    Unavailable(String),
}

/// The result of every operation of the contract.
pub type Result<T> = std::result::Result<T, Error>;

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::NotFound(s) => write!(f, "not found: {s}"),
            Error::Invalid(s) => write!(f, "invalid: {s}"),
            Error::Conflict(s) => write!(f, "conflict: {s}"),
            Error::Unavailable(s) => write!(f, "unavailable: {s}"),
        }
    }
}

impl std::error::Error for Error {}
