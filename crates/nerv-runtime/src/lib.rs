//! The runtime around an engine: what a script can reach and when it runs.

mod event_loop;
mod modules;
mod ops;
mod typescript;

use std::fmt;
use std::path::Path;

use nerv_engine::{Engine, ScriptError};

pub use event_loop::EventLoop;
pub use modules::FileModules;
pub use ops::Host;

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

/// Runs the prelude, then the file at `path` as the main module, then the event loop until nothing is left.
/// The engine must have been made with `event_loop` as its scheduler.
pub fn run_file(
    engine: &mut impl Engine,
    event_loop: &EventLoop,
    path: &Path,
) -> Result<(), RunError> {
    // The absolute path names the module, so stack traces point at the real file.
    let path = std::fs::canonicalize(path).map_err(|error| RunError::Missing {
        path: path.display().to_string(),
        error,
    })?;

    engine
        .run_main(modules::PRELUDE)
        .map_err(RunError::Script)?;

    event_loop
        .run(engine, &path.to_string_lossy())
        .map_err(RunError::Script)
}
