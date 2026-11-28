//! The runtime around an engine: what a script can reach and when it runs.

mod modules;
mod typescript;

use std::fmt;
use std::path::Path;

use nerv_engine::{Engine, ScriptError};

pub use modules::FileModules;

#[derive(Debug)]
pub enum RunError {
    /// The script file could not be found.
    Missing { path: String, error: std::io::Error },
    /// The script did not compile or ran and threw.
    Script(ScriptError),
}

impl fmt::Display for RunError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing { path, error } => write!(f, "cannot read {path}: {error}"),
            Self::Script(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for RunError {}

/// Runs the file at `path` as the main module; its imports go through the engine's `Modules`.
pub fn run_file(engine: &mut impl Engine, path: &Path) -> Result<(), RunError> {
    // The absolute path names the module, so stack traces point at the real file.
    let path = std::fs::canonicalize(path).map_err(|error| RunError::Missing {
        path: path.display().to_string(),
        error,
    })?;

    engine
        .run_main(&path.to_string_lossy())
        .map_err(RunError::Script)
}
