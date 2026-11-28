//! The runtime around an engine: what a script can reach and when it runs.

mod event_loop;
mod modules;
mod ops;
mod typescript;

use std::fmt;

use nerv_engine::{Engine, ScriptError};

pub use event_loop::EventLoop;
pub use modules::FileModules;
pub use ops::{Host, TestProgress};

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

/// Runs the prelude, then the host's script as the main module, then the event loop until
/// nothing is left. The engine must have been made with `event_loop` as its scheduler and
/// `host` for its sync ops.
pub fn run_file(
    engine: &mut impl Engine,
    event_loop: &EventLoop,
    host: &Host,
) -> Result<(), RunError> {
    run_main(engine, event_loop, &host.script_path().to_string_lossy())
}

/// Like `run_file`, for a test file: it is imported, and the tests it registered run once it
/// has evaluated. Progress goes to `host.test_progress()`.
pub fn run_test_file(
    engine: &mut impl Engine,
    event_loop: &EventLoop,
    host: &Host,
) -> Result<(), RunError> {
    let main = format!(
        "{}{}",
        modules::TEST_ENTRY,
        host.script_path().to_string_lossy()
    );

    run_main(engine, event_loop, &main)
}

fn run_main(engine: &mut impl Engine, event_loop: &EventLoop, main: &str) -> Result<(), RunError> {
    engine
        .run_main(modules::PRELUDE)
        .map_err(RunError::Script)?;

    event_loop.run(engine, main).map_err(RunError::Script)
}
