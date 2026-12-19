//! The runtime around an engine: what a script can reach and when it runs.

mod child;
mod commonjs;
mod crypto;
mod event_loop;
mod files;
mod http;
mod intl;
mod modules;
mod net_info;
mod ops;
mod packages;
mod resources;
mod signals;
mod sqlite;
mod sys_info;
mod tsconfig;
mod typescript;
mod ui;
mod urls;
mod watch;
mod worker;

use std::fmt;

use nerv_engine::{Engine, ScriptError, Stop};

pub use event_loop::EventLoop;
pub use modules::{FileModules, bytecode_file_name, stable_name};
pub use ops::{Host, TestProgress};
pub use worker::{Envelope, Launcher, Link};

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
/// `host` for its sync ops. Gives the exit code: 0, or what the script passed to `exit`.
pub fn run_file(
    engine: &mut impl Engine,
    event_loop: &EventLoop,
    host: &Host,
) -> Result<i32, RunError> {
    run_main(engine, event_loop, &host.script_path().to_string_lossy())
}

/// Like `run_file`, for a test file: it is imported, and the tests it registered run once it
/// has evaluated. Progress goes to `host.test_progress()`. The host should be made with
/// `Host::for_tests`, so `exit` fails a test instead of ending the run.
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

    match run_main(engine, event_loop, &main)? {
        0 => Ok(()),
        code => Err(RunError::Script(ScriptError::new(format!(
            "the file ended the run with exit code {code}"
        )))),
    }
}

/// Like `run_file`, for a worker's script: the worker's scope (`self`, `postMessage`,
/// `onmessage`) is put in place first. The host should be made with `Host::for_worker`, and
/// its inbox given with `Host::set_inbox`.
pub fn run_worker(
    engine: &mut impl Engine,
    event_loop: &EventLoop,
    host: &Host,
) -> Result<i32, RunError> {
    let main = host.script_path().to_string_lossy().into_owned();
    let result = engine
        .run_main(modules::PRELUDE)
        .and_then(|()| engine.run_main(modules::WORKER_SCOPE))
        .and_then(|()| event_loop.run(engine, &main));

    stopped(result)
}

fn run_main(engine: &mut impl Engine, event_loop: &EventLoop, main: &str) -> Result<i32, RunError> {
    let result = engine
        .run_main(modules::PRELUDE)
        .and_then(|()| event_loop.run(engine, main));

    stopped(result)
}

fn stopped(result: Result<(), Stop>) -> Result<i32, RunError> {
    match result {
        Ok(()) => Ok(0),
        Err(Stop::Exit(code)) => Ok(code),
        Err(Stop::Error(error)) => Err(RunError::Script(error)),
    }
}
