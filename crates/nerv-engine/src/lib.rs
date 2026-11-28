//! The boundary between nerv and a JavaScript engine. It stays thin: it grows only by what
//! the runtime really asks of an engine.

use std::fmt;
use std::rc::Rc;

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

pub trait Engine {
    /// Loads the module called `name` through `Modules`, runs it and returns once it has
    /// finished.
    fn run_main(&mut self, name: &str) -> Result<(), ScriptError>;
}
