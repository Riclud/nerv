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

pub trait Engine {
    /// Runs `source` as an ES module called `name` (a path, so stacks point at the file)
    /// and returns once it has finished.
    fn run_module(&mut self, name: &str, source: &str) -> Result<(), ScriptError>;
}
