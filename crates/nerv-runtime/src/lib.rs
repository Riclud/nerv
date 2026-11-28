//! The runtime around an engine: what a script can reach and when it runs.

use std::fmt;
use std::path::Path;

use nerv_engine::{Engine, ScriptError};

#[derive(Debug)]
pub enum RunError {
    /// The script file could not be read.
    Read { path: String, error: std::io::Error },
    /// The script ran and threw.
    Script(ScriptError),
}

impl fmt::Display for RunError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Read { path, error } => write!(f, "cannot read {path}: {error}"),
            Self::Script(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for RunError {}

/// Runs the file at `path` as the main module.
pub fn run_file(engine: &mut impl Engine, path: &Path) -> Result<(), RunError> {
    let read_error = |error| RunError::Read {
        path: path.display().to_string(),
        error,
    };

    // The absolute path names the module, so stack traces point at the real file.
    let path = std::fs::canonicalize(path).map_err(read_error)?;
    let source = std::fs::read_to_string(&path).map_err(read_error)?;

    engine
        .run_module(&path.to_string_lossy(), &source)
        .map_err(RunError::Script)
}
