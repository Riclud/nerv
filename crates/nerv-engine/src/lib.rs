//! The boundary between nerv and a JavaScript engine. It stays thin: it grows only by what
//! the runtime really asks of an engine.

use std::fmt;
use std::rc::Rc;
use std::time::Duration;

/// Where a line printed by a script goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stream {
    Out,
    Err,
}

/// Receives every line a script prints; the runtime decides where it ends up.
pub type Output = Rc<dyn Fn(Stream, &str)>;

/// A script failed: an uncaught exception, already rendered with its stack.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScriptError {
    pub message: String,
}

impl ScriptError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl fmt::Display for ScriptError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ScriptError {}

/// Where modules come from. The runtime owns it, so finding, reading and compiling files
/// (TypeScript included) stays out of the engine.
pub trait Modules {
    /// The name of the module `specifier` points at, imported from the module `base`.
    fn resolve(&self, base: &str, specifier: &str) -> Result<String, String>;

    /// The JavaScript code of the module called `name`.
    fn load(&self, name: &str) -> Result<String, String>;

    /// Where a 1-based line and column of loaded code were in the module's own source,
    /// when the two differ (compiled TypeScript); stacks show the original place.
    fn original_position(&self, name: &str, line: u32, column: u32) -> Option<(u32, u32)>;
}

/// The event loop as the engine sees it: the engine registers callbacks, the loop decides
/// when they are due and calls the engine back.
pub trait Scheduler {
    /// Calls `Engine::fire_timer(id)` once `delay` has passed, and again every `delay` when
    /// `repeat` is set, until the timer is cleared.
    fn set_timer(&self, id: u64, delay: Duration, repeat: bool);

    fn clear_timer(&self, id: u64);
}

/// What an engine has to give the runtime: the main module, then callbacks when the loop
/// says so. Every call runs the microtasks it queued before returning.
pub trait Engine {
    /// Loads the module called `name` through `Modules` and starts it. A module with
    /// top-level await keeps running in later turns; see `main_result`.
    fn run_main(&mut self, name: &str) -> Result<(), ScriptError>;

    /// `None` while the main module still waits on a top-level await.
    fn main_result(&mut self) -> Option<Result<(), ScriptError>>;

    fn fire_timer(&mut self, id: u64) -> Result<(), ScriptError>;

    /// A promise that was rejected and is still unhandled once the microtasks have run.
    fn take_unhandled_rejection(&mut self) -> Option<ScriptError>;
}
