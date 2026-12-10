//! Configuration types, their TOML schema, validation, name rules and migrations (ADR 0015).
//!
//! No I/O: callers pass file contents in and get them out (ADR 0013).
//!
//! Each kind of file parses in two passes: the schema (strict keys, types, codes, the fields each
//! action needs), whose errors make the file **broken** and name the key and line; then the
//! ranges, whose out-of-range values are **clamped** with a [`Warning`] (ADR 0015, Errors vs
//! warnings). Writing goes through [`rewrite::merge`], which keeps a hand-edited file's comments.

pub mod config;
pub mod delete;
pub mod device_settings;
pub mod forget;
pub mod icx;
pub mod ids;
pub mod macros;
pub mod mapping;
pub mod millis;
pub mod names;
mod parse;
pub mod preset;
pub mod profile;
pub mod rewrite;
pub mod settings;
pub mod share;
pub mod state;

use std::fmt;

/// The one format version of every file and of `.icx` (ADR 0015).
pub const VERSION: u32 = 1;

/// Why a configuration file can't be used (`SPEC.md` §5.2 Emergency stop and failures).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LoadError {
    /// Not valid TOML, an unknown key, a wrong type, an unknown value or code name, a missing
    /// `version` or `name`. The message names the key and, where it can, the line.
    Broken(String),
    /// Written by a newer version of the app: unreadable, but not damaged (`SPEC.md` §6.3).
    Newer(u32),
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LoadError::Broken(e) => f.write_str(e),
            LoadError::Newer(v) => write!(
                f,
                "made by a newer version of Input Configurator (format {v}, this version reads {VERSION})"
            ),
        }
    }
}

impl std::error::Error for LoadError {}

/// A value that was out of range and got clamped, or a rule a hand edit broke. The item still
/// loads; the GUI shows a warning marker (ADR 0015).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Warning {
    /// Where, as a TOML path: `mappings."side12/KEY_1".interval-ms`, `name`.
    pub key: String,
    pub message: String,
}

impl Warning {
    pub(crate) fn new(key: impl Into<String>, message: impl Into<String>) -> Warning {
        Warning {
            key: key.into(),
            message: message.into(),
        }
    }
}

impl fmt::Display for Warning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.key, self.message)
    }
}

/// A file that loaded, with what was clamped or breaks a rule.
#[derive(Clone, Debug, PartialEq)]
pub struct Parsed<T> {
    pub item: T,
    pub warnings: Vec<Warning>,
}
