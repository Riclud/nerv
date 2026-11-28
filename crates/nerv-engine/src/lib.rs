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

/// Receives what a script prints, as it is: a console line ends with its `\n`, and
/// `process.stdout.write` passes text without one. The runtime decides where it ends up.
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

/// Why the program stops before the loop runs out of work.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stop {
    /// An uncaught exception nobody took, already rendered with its stack.
    Error(ScriptError),
    /// The script called `exit(code)`; none of it runs any more.
    Exit(i32),
}

impl From<ScriptError> for Stop {
    fn from(error: ScriptError) -> Self {
        Self::Error(error)
    }
}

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

    /// The engine's compiled form of `code`, kept from an earlier run, so a big file is not
    /// parsed again. The engine checks that it can read it and compiles anew when not.
    fn bytecode(&self, _name: &str, _code: &str) -> Option<Vec<u8>> {
        None
    }

    /// Keeps the compiled form of `code` for the next run.
    fn keep_bytecode(&self, _name: &str, _code: &str, _bytecode: &[u8]) {}
}

/// A value copied between JS and the runtime. Buffers shared without copying come later,
/// when there is a real workload to measure them on. Objects keep their key order.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Undefined,
    Null,
    Bool(bool),
    Number(f64),
    String(String),
    Bytes(Vec<u8>),
    Array(Vec<Value>),
    Object(Vec<(String, Value)>),
    /// An array of objects that all have these keys, in this order: rows of a table. The
    /// keys come once, so an engine can make them once for all the rows.
    Records {
        keys: Vec<String>,
        rows: Vec<Vec<Value>>,
    },
}

/// An op that failed; JS sees an `Error` with this `code` (like Node's `ENOENT`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpError {
    pub code: Option<String>,
    pub message: String,
}

impl OpError {
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: Some(code.into()),
            message: message.into(),
        }
    }
}

/// A call from JS into the runtime: `op(name, ...args)` returns a promise, and the runtime
/// answers later with a `Completion` carrying the same `id`.
#[derive(Debug, Clone, PartialEq)]
pub struct OpCall {
    pub id: u64,
    pub name: String,
    pub args: Vec<Value>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Completion {
    pub id: u64,
    pub result: Result<Value, OpError>,
}

/// The event loop as the engine sees it: the engine registers callbacks, the loop decides
/// when they are due and calls the engine back.
pub trait Scheduler {
    /// Calls `Engine::fire_timer(id)` once `delay` has passed, and again every `delay` when
    /// `repeat` is set, until the timer is cleared.
    fn set_timer(&self, id: u64, delay: Duration, repeat: bool);

    fn clear_timer(&self, id: u64);

    /// Stops the timer from keeping the program alive: it still fires while something else
    /// does, and the program ends when only such timers are left. The runtime itself needs
    /// this for `AbortSignal.timeout`, which must not hold a finished program open.
    fn unref_timer(&self, id: u64);

    /// Starts an op and returns at once; its result comes back through
    /// `Engine::complete_ops`.
    fn start_op(&self, call: OpCall);

    /// Gives up on an op that has not been answered: the work is dropped where it can be
    /// (a request stops, a read that waits is forgotten, hashing stops at its next chunk; a
    /// plain blocking call already under way finishes), and the op never produces a `Completion`, even if one was just about to
    /// arrive. It is how `fetch` honours an `AbortSignal`. An unknown or finished `id` is
    /// ignored.
    fn cancel_op(&self, id: u64);
}

/// Instant runtime calls: `opSync(name, ...args)` in JS. It is a trait of its own because
/// nothing here is scheduled: the answer is there before the call returns, so it does not
/// belong with the timers and async ops of `Scheduler`.
pub trait SyncOps {
    /// Answers the call at once. JS sees a thrown `Error` with the `code` of an `OpError`.
    fn call_sync(&self, name: &str, args: Vec<Value>) -> Result<Value, OpError>;
}

/// What an engine has to give the runtime: the main module, then callbacks when the loop
/// says so. Every call runs the microtasks it queued before returning, and stops with
/// `Stop::Exit` once the script has called `exit`: after that no more of its code runs.
pub trait Engine {
    /// Loads the module called `name` through `Modules` and starts it. A module with
    /// top-level await keeps running in later turns; see `main_result`.
    fn run_main(&mut self, name: &str) -> Result<(), Stop>;

    /// `None` while the main module still waits on a top-level await.
    fn main_result(&mut self) -> Option<Result<(), ScriptError>>;

    /// Calls the timer's callback. An exception it throws goes to the script's uncaught
    /// handler when it set one, and otherwise stops the program.
    fn fire_timer(&mut self, id: u64) -> Result<(), Stop>;

    /// Settles the promises of finished ops, all in one turn: settling only queues the
    /// reactions, so their order is the same as one by one.
    fn complete_ops(&mut self, completions: Vec<Completion>) -> Result<(), Stop>;

    /// Deals with the promises that were rejected and are still unhandled once the
    /// microtasks have run: each goes to the uncaught handler, or the first one stops the
    /// program.
    fn check_rejections(&mut self) -> Result<(), Stop>;
}
