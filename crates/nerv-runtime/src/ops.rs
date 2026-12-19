//! The ops the runtime answers. Each one is a future on Tokio's threads; JS never waits for
//! it, the loop hands the result back once it is there.

use std::cell::RefCell;
use std::future::Future;
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Instant, SystemTime};

use nerv_engine::{OpError, SyncOps, Value};
use sha2::{Digest, Sha256};

use crate::RunError;
use crate::resources::{Resource, Resources};

pub type OpFuture = Pin<Box<dyn Future<Output = Result<Value, OpError>> + Send>>;

/// The future for an op, or an error at once when there is no such op or its arguments
/// are wrong.
pub fn start(
    resources: &Arc<Resources>,
    name: &str,
    args: Vec<Value>,
) -> Result<OpFuture, OpError> {
    let mut args = Args::new(name, args);
    let resources = resources.clone();

    if let Some(call) = crate::files::call(name, &mut args) {
        return Ok(Box::pin(blocking(name.to_string(), call?)));
    }

    let future: OpFuture = match name {
        "fs.open" => Box::pin(open(resources, args.string(0)?, open_options(&mut args)?)),
        "fs.sync" => Box::pin(sync(resources, args.id(0)?)),
        "res.read" => Box::pin(read(
            resources,
            args.id(0)?,
            args.size(1)?,
            args.position(2)?,
        )),
        "res.readAll" => Box::pin(read_all(resources, args.id(0)?)),
        "res.write" => Box::pin(write(resources, args.id(0)?, args.text_or_bytes(1)?)),
        "res.sync" => Box::pin(sync(resources, args.id(0)?)),
        "res.close" => Box::pin(close(resources, args.id(0)?)),
        "hash.sha256File" => Box::pin(sha256_file(args.string(0)?)),
        "http.serve" => {
            let (id, max_body) = (args.id(0)?, args.number(1)?);

            Box::pin(crate::http::serve(resources, id, max_body as u64))
        }
        "http.gone" => Box::pin(crate::http::gone(resources, args.id(0)?)),
        "process.signalNext" => Box::pin(crate::signals::next(resources, args.id(0)?)),
        "fs.watchNext" => Box::pin(crate::watch::next(resources, args.id(0)?)),
        "http.next" => Box::pin(crate::http::next(resources, args.id(0)?)),
        // tokio's stdin reads on a blocking thread, so a script waiting for input blocks nothing.
        "process.stdin" => Box::pin(async move {
            Ok(Value::Number(
                resources.add(Resource::Stdin(tokio::io::stdin())) as f64,
            ))
        }),
        "worker.start" => {
            let path = args.path(0)?;

            Box::pin(async move { resources.start_worker(path) })
        }
        "worker.post" => {
            let id = args.id(0)?;
            let message = args.take(1);

            Box::pin(async move {
                resources
                    .post_to_worker(id, message)
                    .await
                    .map(|()| Value::Undefined)
            })
        }
        "worker.next" => {
            let id = args.id(0)?;

            Box::pin(async move {
                let envelope = resources.next_from_worker(id).await?;

                Ok(match envelope {
                    None => Value::Null,
                    Some(crate::worker::Envelope::Message(data)) => {
                        Value::Object(vec![("data".into(), data)])
                    }
                    Some(crate::worker::Envelope::Error(message)) => {
                        Value::Object(vec![("error".into(), Value::String(message))])
                    }
                })
            })
        }
        "worker.terminate" => {
            let id = args.id(0)?;

            Box::pin(async move {
                resources.terminate_worker(id);

                Ok(Value::Undefined)
            })
        }
        "worker.receive" => {
            let id = args.id(0)?;

            Box::pin(async move {
                let message: Option<Value> = resources.next_from_parent(id).await?;

                Ok(message.unwrap_or(Value::Null))
            })
        }
        "process.spawn" => {
            let spawn = crate::child::parse(args.string(0)?, args.take(1), args.take(2))?;

            // On Tokio, which watches the child for its exit.
            Box::pin(async move { crate::child::start(&resources, &spawn) })
        }
        "process.wait" => {
            let id = args.id(0)?;

            Box::pin(async move { resources.wait_child(id).await })
        }
        "net.fetchStart" => Box::pin(fetch_start(
            resources,
            args.string(0)?,
            args.string(1)?,
            args.pairs(2)?,
        )),
        "net.fetchFinish" => Box::pin(fetch_finish(resources, args.id(0)?)),
        "net.fetch" => Box::pin(fetch(
            resources,
            args.string(0)?,
            args.string(1)?,
            args.pairs(2)?,
            args.body(3)?,
        )),
        _ => return Err(no_such_op(name)),
    };

    Ok(future)
}

/// Runs a file call on a blocking thread.
async fn blocking(name: String, call: crate::files::FileCall) -> Result<Value, OpError> {
    tokio::task::spawn_blocking(call)
        .await
        .map_err(|error| OpError::new("EIO", format!("EIO: op {name} failed: {error}")))?
}

/// What the runtime answers on the spot (`opSync` in JS), and what it knows about the
/// running program.
pub struct Host {
    args: Vec<String>,
    exec_path: PathBuf,
    script_path: PathBuf,
    tests: RefCell<TestProgress>,
    // The moment the host was made, which `performance.now()` counts from; `time_origin` is
    // the same moment on the wall clock, in milliseconds since 1970.
    started: Instant,
    time_origin: f64,
    // Under `nerv test`, `exit` throws: one test must not end the run of all of them.
    testing: bool,
    hashes: crate::crypto::Hashes,
    databases: crate::sqlite::Databases,
    collators: crate::intl::Collators,
    // The loop's resources, for the sync calls that make one (a server's port).
    resources: std::cell::OnceCell<Arc<crate::resources::Resources>>,
    io: std::cell::OnceCell<crate::event_loop::Io>,
    // In a worker: the way back to the parent, and the id of the parent's messages.
    parent: Option<std::sync::Mutex<tokio::sync::mpsc::UnboundedSender<crate::worker::Envelope>>>,
    inbox: std::cell::Cell<Option<u64>>,
}

/// How far the tests of a file got, as `nerv:test` reported it. The runner keeps it here,
/// not in JS, so it is still known when the event loop ends under a running test.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct TestProgress {
    /// The test that has begun and not ended.
    pub running: Option<String>,
    pub passed: u32,
    pub failed: u32,
    pub skipped: u32,
}

impl Host {
    /// `script` is the main module; `args` are the command line arguments after it.
    pub fn new(script: &Path, args: Vec<String>) -> Result<Self, RunError> {
        // The absolute path names the module, so stack traces point at the real file.
        let script_path = std::fs::canonicalize(script).map_err(|error| RunError::Missing {
            path: script.display().to_string(),
            error,
        })?;

        // A binary that cannot find itself still runs; `execPath` is just what it was called.
        let exec_path = std::env::current_exe()
            .and_then(std::fs::canonicalize)
            .unwrap_or_else(|_| PathBuf::from(std::env::args().next().unwrap_or_default()));

        Ok(Self {
            args,
            exec_path,
            script_path,
            tests: RefCell::default(),
            started: Instant::now(),
            time_origin: millis(SystemTime::now()),
            testing: false,
            hashes: crate::crypto::Hashes::default(),
            databases: crate::sqlite::Databases::default(),
            collators: crate::intl::Collators::default(),
            parent: None,
            inbox: std::cell::Cell::new(None),
            resources: std::cell::OnceCell::new(),
            io: std::cell::OnceCell::new(),
        })
    }

    /// A host for a test file under `nerv test`.
    pub fn for_tests(script: &Path) -> Result<Self, RunError> {
        Ok(Self {
            testing: true,
            ..Self::new(script, Vec::new())?
        })
    }

    /// A host for a worker's script, with the way back to its parent.
    pub fn for_worker(
        script: &Path,
        outbox: tokio::sync::mpsc::UnboundedSender<crate::worker::Envelope>,
    ) -> Result<Self, RunError> {
        Ok(Self {
            parent: Some(std::sync::Mutex::new(outbox)),
            ..Self::new(script, Vec::new())?
        })
    }

    /// Lets the sync calls reach the event loop's resources.
    pub fn attach(&self, event_loop: &crate::EventLoop) {
        let _ = self.resources.set(event_loop.resources());
        let _ = self.io.set(event_loop.io());
    }

    fn loop_resources(&self) -> Result<&crate::resources::Resources, OpError> {
        self.resources
            .get()
            .map(|resources| resources.as_ref())
            .ok_or_else(|| OpError::new("ENOSYS", "ENOSYS: the host has no event loop"))
    }

    /// Gives the worker its parent's messages, as the resource `id` of its event loop.
    pub fn set_inbox(&self, id: u64) {
        self.inbox.set(Some(id));
    }

    /// Sends what ended the worker to its parent.
    pub fn report_failure(&self, message: String) {
        if let Some(parent) = &self.parent {
            let _ = parent
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .send(crate::worker::Envelope::Error(message));
        }
    }

    fn post_to_parent(&self, message: Value) -> Result<Value, OpError> {
        let parent = self
            .parent
            .as_ref()
            .ok_or_else(|| OpError::new("ENOSYS", "postMessage: this script is not a worker"))?;

        // A parent that let the worker go takes no more messages.
        let _ = parent
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .send(crate::worker::Envelope::Message(message));

        Ok(Value::Undefined)
    }

    pub fn test_progress(&self) -> TestProgress {
        self.tests.borrow().clone()
    }

    /// Counts the running test as failed, because the program ended under it; returns its name.
    pub fn fail_running_test(&self) -> Option<String> {
        let mut tests = self.tests.borrow_mut();
        let name = tests.running.take()?;

        tests.failed += 1;

        Some(name)
    }

    fn test_begin(&self, name: String) {
        self.tests.borrow_mut().running = Some(name);
    }

    fn test_end(&self, outcome: &str) -> Result<(), OpError> {
        let mut tests = self.tests.borrow_mut();

        match outcome {
            "passed" => tests.passed += 1,
            "failed" => tests.failed += 1,
            "skipped" => tests.skipped += 1,
            _ => {
                return Err(OpError::new(
                    "EINVAL",
                    format!("test.end: {outcome} is not a test outcome"),
                ));
            }
        }

        tests.running = None;

        Ok(())
    }

    /// Checks an `exit` before the engine stops the script with the code it gives back.
    fn exit(&self, code: i32) -> Result<Value, OpError> {
        if self.testing {
            return Err(OpError {
                code: None,
                message: format!("exit({code}) was called in a test"),
            });
        }

        Ok(Value::Number(code.into()))
    }

    pub fn script_path(&self) -> &Path {
        &self.script_path
    }
}

impl SyncOps for Host {
    fn call_sync(&self, name: &str, args: Vec<Value>) -> Result<Value, OpError> {
        let mut args = Args::new(name, args);

        // node:fs asks for the file calls at once, for its `*Sync` functions.
        if let Some(call) = crate::files::call(name, &mut args) {
            return call?();
        }

        match name {
            "process.args" => Ok(strings(&self.args)),
            "ui.diff" => crate::ui::diff(args.take(0), args.take(1)),
            "ui.diffCached" => crate::ui::diff_cached(args.take(0)),
            "process.execPath" => Ok(path_value(&self.exec_path)),
            "process.scriptPath" => Ok(path_value(&self.script_path)),
            "process.env" => Ok(environment()),
            "process.cwd" => cwd(),
            "process.write" => write_raw(args.count(0)?, &args.body(1)?.unwrap_or_default()),
            "process.platform" => Ok(platform()),
            "process.terminals" => Ok(terminals()),
            // Sent before the call returns, so a program that exits right after `kill` has
            // sent it.
            "process.kill" => {
                let (id, pid) = (args.id(0)?, args.id(1)?);
                let signal = crate::child::signal_number(&args.string(2)?)?;

                self.loop_resources()?
                    .signal_child(id, pid as u32, signal)
                    .map(|()| Value::Undefined)
            }
            "process.signal" => signal_process(args.id(0)?, args.count(1)?),
            "process.signalOpen" => {
                let io = self
                    .io
                    .get()
                    .ok_or_else(|| OpError::new("ENOSYS", "ENOSYS: the host has no event loop"))?;

                crate::signals::open(self.loop_resources()?, &io.handle(), args.number(0)? as i32)
            }
            "http.bind" => {
                crate::http::bind(self.loop_resources()?, &args.string(0)?, args.port(1)?)
            }
            "http.reply" => crate::http::reply(
                self.loop_resources()?,
                args.id(0)?,
                args.number(1)?,
                args.pairs(2)?,
                args.body(3)?.unwrap_or_default(),
                args.id(4)?,
            ),
            "http.replyStream" => crate::http::reply_stream(
                self.loop_resources()?,
                args.id(0)?,
                args.number(1)?,
                args.pairs(2)?,
                args.id(3)?,
            ),
            "fs.watch" => crate::watch::start(self.loop_resources()?, args.path(0)?, args.flag(1)?),
            "worker.inbox" => Ok(self
                .inbox
                .get()
                .map_or(Value::Null, |id| Value::Number(id as f64))),
            "worker.postToParent" => self.post_to_parent(args.take(0)),
            "intl.collator" => self.collators.get(
                &args.string(0)?,
                &args.string(1)?,
                args.flag(2)?,
                args.flag(3)?,
            ),
            "intl.compare" => {
                self.collators
                    .compare(args.count(0)?, &args.string(1)?, &args.string(2)?)
            }
            "process.spawnSync" => {
                let spawn = crate::child::parse(args.string(0)?, args.take(1), args.take(2))?;

                crate::child::run_sync(&spawn, args.body(3)?)
            }
            "sqlite.open" => self
                .databases
                .open(&args.string(0)?, args.flag(1)?, args.flag(2)?),
            "sqlite.close" => Ok(self.databases.close(args.id(0)?)),
            "sqlite.exec" => self.databases.exec(args.id(0)?, &args.string(1)?),
            "sqlite.prepare" => self.databases.prepare(args.id(0)?, &args.string(1)?),
            "sqlite.run" => self
                .databases
                .run(args.id(0)?, &args.string(1)?, args.take(2)),
            "sqlite.runMany" => {
                self.databases
                    .run_many(args.id(0)?, &args.string(1)?, args.take(2))
            }
            "sqlite.query" => {
                let id = args.id(0)?;
                let sql = args.string(1)?;
                let params = args.take(2);

                self.databases
                    .query(id, &sql, params, args.flag(3)?, args.count(4)?)
            }
            "url.parse" => {
                let input = args.string(0)?;

                match args.take(1) {
                    Value::String(base) => crate::urls::parse(&input, Some(&base)),
                    _ => crate::urls::parse(&input, None),
                }
            }
            "url.set" => crate::urls::set(&args.string(0)?, &args.string(1)?, &args.string(2)?),
            "url.parseQuery" => Ok(crate::urls::parse_query(&args.string(0)?)),
            "url.serializeQuery" => Ok(crate::urls::serialize_query(args.pairs(0)?)),
            "crypto.random" => crate::crypto::random(args.size(0)?),
            "crypto.hashStart" => self.hashes.start(&args.string(0)?, None),
            "crypto.hmacStart" => self
                .hashes
                .start(&args.string(0)?, Some(args.text_or_bytes(1)?)),
            "crypto.hashUpdate" => self.hashes.update(args.id(0)?, &args.text_or_bytes(1)?),
            "crypto.hashFinish" => self.hashes.finish(args.id(0)?),
            "crypto.hashDrop" => Ok(self.hashes.drop_hash(args.id(0)?)),
            "os.networkInterfaces" => crate::net_info::network_interfaces(),
            "os.hostname" => Ok(Value::String(
                std::fs::read_to_string("/proc/sys/kernel/hostname")
                    .map_or_else(|_| "localhost".to_string(), |name| name.trim().to_string()),
            )),
            "os.memory" => Ok(crate::sys_info::memory()),
            "os.uptime" => Ok(crate::sys_info::uptime()),
            "os.loadavg" => Ok(crate::sys_info::load_average()),
            "os.kernel" => crate::sys_info::kernel(),
            "os.user" => Ok(crate::sys_info::user()),
            "os.parallelism" => Ok(Value::Number(
                std::thread::available_parallelism().map_or(1, usize::from) as f64,
            )),
            "time.now" => Ok(Value::Number(self.started.elapsed().as_secs_f64() * 1000.0)),
            "time.origin" => Ok(Value::Number(self.time_origin)),
            "hash.sha256" => Ok(Value::String(sha256(&args.text_or_bytes(0)?))),
            "test.begin" => {
                self.test_begin(args.string(0)?);

                Ok(Value::Undefined)
            }
            "test.end" => self.test_end(&args.string(0)?).map(|()| Value::Undefined),
            "process.exit" => self.exit(args.exit_code(0)?),
            "module.require" => require(&args.string(0)?, &args.string(1)?),
            "module.read" => read_module(&args.string(0)?),
            _ => Err(no_such_op(name)),
        }
    }
}

/// Where `require(specifier)` in the file `from` leads, and what is there. It answers at
/// once, because `require` cannot wait.
fn require(from: &str, specifier: &str) -> Result<Value, OpError> {
    let (path, kind) = crate::commonjs::resolve(Path::new(from), specifier).map_err(|message| {
        OpError::new(
            "MODULE_NOT_FOUND",
            format!("cannot require '{specifier}' from {from}: {message}"),
        )
    })?;

    Ok(Value::Object(vec![
        ("path".into(), path_value(&path)),
        ("kind".into(), Value::String(kind.name().to_string())),
    ]))
}

/// The code of a required file. It is read on the JS thread, as `require` must be.
fn read_module(path: &str) -> Result<Value, OpError> {
    let code = std::fs::read_to_string(path).map_err(|error| io_error(error, "read", path))?;

    Ok(Value::String(code))
}

fn strings(items: &[String]) -> Value {
    Value::Array(items.iter().cloned().map(Value::String).collect())
}

fn path_value(path: &Path) -> Value {
    Value::String(path.to_string_lossy().into_owned())
}

fn environment() -> Value {
    let mut vars: Vec<(String, String)> = std::env::vars_os()
        .map(|(key, value)| {
            (
                key.to_string_lossy().into_owned(),
                value.to_string_lossy().into_owned(),
            )
        })
        .collect();

    vars.sort();

    Value::Object(
        vars.into_iter()
            .map(|(key, value)| (key, Value::String(value)))
            .collect(),
    )
}

/// Node's `process.kill(pid, signal)`; signal 0 only asks whether the process is there.
fn signal_process(pid: u64, signal: usize) -> Result<Value, OpError> {
    #[cfg(unix)]
    {
        unsafe extern "C" {
            fn kill(pid: i32, signal: i32) -> i32;
        }

        let pid = i32::try_from(pid).map_err(|_| OpError::new("ESRCH", "kill ESRCH"))?;
        let signal = i32::try_from(signal).map_err(|_| OpError::new("EINVAL", "kill EINVAL"))?;

        // SAFETY: kill only sends a signal (or, for 0, checks that the process is there).
        if unsafe { kill(pid, signal) } != 0 {
            let error = std::io::Error::last_os_error();
            let code = match error.raw_os_error() {
                Some(1) => "EPERM",
                Some(3) => "ESRCH",
                _ => "EINVAL",
            };

            return Err(OpError::new(code, format!("kill {code}")));
        }
    }

    Ok(Value::Bool(true))
}

/// Whether stdin, stdout and stderr are terminals.
fn terminals() -> Value {
    use std::io::IsTerminal;

    Value::Array(vec![
        Value::Bool(std::io::stdin().is_terminal()),
        Value::Bool(std::io::stdout().is_terminal()),
        Value::Bool(std::io::stderr().is_terminal()),
    ])
}

/// The system, the processor and the process id, named as Node names them.
fn platform() -> Value {
    let os = match std::env::consts::OS {
        "macos" => "darwin",
        "windows" => "win32",
        other => other,
    };

    let arch = match std::env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        "x86" => "ia32",
        other => other,
    };

    Value::Object(vec![
        ("platform".into(), Value::String(os.to_string())),
        ("arch".into(), Value::String(arch.to_string())),
        ("pid".into(), Value::Number(f64::from(std::process::id()))),
    ])
}

fn cwd() -> Result<Value, OpError> {
    let dir =
        std::env::current_dir().map_err(|error| io_error(error, "get", "the working directory"))?;

    Ok(path_value(&dir))
}

fn no_such_op(name: &str) -> OpError {
    OpError::new("ENOSYS", format!("there is no op called {name}"))
}

/// The arguments of one op call, taken out one by one with their types checked.
pub(crate) struct Args<'a> {
    op: &'a str,
    values: Vec<Value>,
}

impl<'a> Args<'a> {
    fn new(op: &'a str, values: Vec<Value>) -> Self {
        Self { op, values }
    }

    fn take(&mut self, index: usize) -> Value {
        match self.values.get_mut(index) {
            Some(value) => std::mem::replace(value, Value::Undefined),
            None => Value::Undefined,
        }
    }

    pub(crate) fn string(&mut self, index: usize) -> Result<String, OpError> {
        match self.take(index) {
            Value::String(text) => Ok(text),
            _ => Err(self.wrong(index, "a string")),
        }
    }

    pub(crate) fn bytes(&mut self, index: usize) -> Result<Vec<u8>, OpError> {
        match self.take(index) {
            Value::Bytes(bytes) => Ok(bytes),
            _ => Err(self.wrong(index, "a Uint8Array")),
        }
    }

    /// A list of `[name, value]` string pairs, like request headers.
    fn pairs(&mut self, index: usize) -> Result<Vec<(String, String)>, OpError> {
        let Value::Array(items) = self.take(index) else {
            return Err(self.wrong(index, "an array of pairs"));
        };

        items
            .into_iter()
            .map(|item| match item {
                Value::Array(pair) => match <[Value; 2]>::try_from(pair) {
                    Ok([Value::String(name), Value::String(value)]) => Some((name, value)),
                    _ => None,
                },
                _ => None,
            })
            .collect::<Option<Vec<_>>>()
            .ok_or_else(|| self.wrong(index, "an array of [string, string] pairs"))
    }

    /// A request body: text, bytes, or nothing.
    fn body(&mut self, index: usize) -> Result<Option<Vec<u8>>, OpError> {
        match self.take(index) {
            Value::Undefined | Value::Null => Ok(None),
            Value::String(text) => Ok(Some(text.into_bytes())),
            Value::Bytes(bytes) => Ok(Some(bytes)),
            _ => Err(self.wrong(index, "a string, a Uint8Array or null")),
        }
    }

    /// Text (taken as its UTF-8 bytes) or bytes.
    pub(crate) fn text_or_bytes(&mut self, index: usize) -> Result<Vec<u8>, OpError> {
        bytes_from(self.take(index)).ok_or_else(|| self.wrong(index, "a string or a Uint8Array"))
    }

    pub(crate) fn flag(&mut self, index: usize) -> Result<bool, OpError> {
        match self.take(index) {
            Value::Bool(flag) => Ok(flag),
            _ => Err(self.wrong(index, "a boolean")),
        }
    }

    pub(crate) fn number(&mut self, index: usize) -> Result<f64, OpError> {
        match self.take(index) {
            Value::Number(number) if number.is_finite() => Ok(number),
            _ => Err(self.wrong(index, "a finite number")),
        }
    }

    /// A count of things: a whole number of zero or more.
    pub(crate) fn count(&mut self, index: usize) -> Result<usize, OpError> {
        match self.take(index) {
            Value::Number(number) if number.fract() == 0.0 && number >= 0.0 => Ok(number as usize),
            _ => Err(self.wrong(index, "a whole number of zero or more")),
        }
    }

    /// Where in a file to read: a whole number of zero or more, or nothing.
    pub(crate) fn position(&mut self, index: usize) -> Result<Option<u64>, OpError> {
        match self.take(index) {
            Value::Undefined | Value::Null => Ok(None),
            Value::Number(number) if number.fract() == 0.0 && number >= 0.0 => {
                Ok(Some(number as u64))
            }
            _ => Err(self.wrong(index, "a whole number of zero or more")),
        }
    }

    /// A TCP port, 0 for any free one.
    fn port(&mut self, index: usize) -> Result<u16, OpError> {
        match self.take(index) {
            Value::Number(number) if number.fract() == 0.0 && (0.0..=65535.0).contains(&number) => {
                Ok(number as u16)
            }
            _ => Err(self.wrong(index, "a port from 0 to 65535")),
        }
    }

    /// A file path: text, or the bytes of a name that is not UTF-8 (Node takes a Buffer for
    /// one), which go to the system as they are.
    pub(crate) fn path(&mut self, index: usize) -> Result<PathBuf, OpError> {
        path_from(self.take(index)).ok_or_else(|| self.wrong(index, "a path"))
    }

    /// Many paths in one argument, each as `path` takes one.
    pub(crate) fn paths(&mut self, index: usize) -> Result<Vec<PathBuf>, OpError> {
        let Value::Array(items) = self.take(index) else {
            return Err(self.wrong(index, "an array of paths"));
        };

        items
            .into_iter()
            .map(|item| path_from(item).ok_or_else(|| self.wrong(index, "an array of paths")))
            .collect()
    }

    /// `[path, text or bytes]` pairs for a batched write.
    pub(crate) fn writes(&mut self, index: usize) -> Result<Vec<(PathBuf, Vec<u8>)>, OpError> {
        self.pair_list(index, "an array of [path, data] pairs", |pair| {
            let [path, data] = pair;

            Some((path_from(path)?, bytes_from(data)?))
        })
    }

    /// `[from, to]` path pairs for a batched copy or rename.
    pub(crate) fn path_pairs(&mut self, index: usize) -> Result<Vec<(PathBuf, PathBuf)>, OpError> {
        self.pair_list(index, "an array of [from, to] path pairs", |pair| {
            let [from, to] = pair;

            Some((path_from(from)?, path_from(to)?))
        })
    }

    fn pair_list<T>(
        &mut self,
        index: usize,
        expected: &str,
        read: impl Fn([Value; 2]) -> Option<T>,
    ) -> Result<Vec<T>, OpError> {
        let Value::Array(items) = self.take(index) else {
            return Err(self.wrong(index, expected));
        };

        items
            .into_iter()
            .map(|item| {
                let Value::Array(pair) = item else {
                    return Err(self.wrong(index, expected));
                };

                let Ok(pair) = <[Value; 2]>::try_from(pair) else {
                    return Err(self.wrong(index, expected));
                };

                read(pair).ok_or_else(|| self.wrong(index, expected))
            })
            .collect()
    }

    /// The id of a resource.
    fn id(&mut self, index: usize) -> Result<u64, OpError> {
        match self.take(index) {
            Value::Number(number) if number.fract() == 0.0 && number >= 1.0 => Ok(number as u64),
            _ => Err(self.wrong(index, "a resource id")),
        }
    }

    /// How many bytes to read at most: a whole number from 1 to 64 MiB.
    fn size(&mut self, index: usize) -> Result<usize, OpError> {
        match self.take(index) {
            Value::Number(number)
                if number.fract() == 0.0 && (1.0..=MAX_READ).contains(&number) =>
            {
                Ok(number as usize)
            }
            _ => Err(self.wrong(index, "a whole number of bytes from 1 to 64 MiB")),
        }
    }

    /// A process exit code: a whole number, or 0 when it is left out.
    fn exit_code(&mut self, index: usize) -> Result<i32, OpError> {
        match self.take(index) {
            Value::Undefined => Ok(0),
            Value::Number(number) if number.fract() == 0.0 && number.abs() < 2e9 => {
                Ok(number as i32)
            }
            _ => Err(self.wrong(index, "a whole number")),
        }
    }

    fn wrong(&self, index: usize, expected: &str) -> OpError {
        OpError::new(
            "EINVAL",
            format!("{}: argument {} must be {expected}", self.op, index + 1),
        )
    }
}

/// A path from a value: text, or the bytes of a name that is not UTF-8.
fn path_from(value: Value) -> Option<PathBuf> {
    match value {
        Value::String(text) => Some(PathBuf::from(text)),
        #[cfg(unix)]
        Value::Bytes(bytes) => {
            use std::os::unix::ffi::OsStringExt;

            Some(PathBuf::from(std::ffi::OsString::from_vec(bytes)))
        }
        _ => None,
    }
}

/// Text as its UTF-8 bytes, or bytes as they are.
fn bytes_from(value: Value) -> Option<Vec<u8>> {
    match value {
        Value::String(text) => Some(text.into_bytes()),
        Value::Bytes(bytes) => Some(bytes),
        _ => None,
    }
}

/// The SHA-256 of a file as lowercase hex. The bytes are read and hashed on a blocking
/// thread, a chunk at a time, and never reach JS. A cancelled op stops it between chunks.
async fn sha256_file(path: String) -> Result<Value, OpError> {
    let target = path.clone();
    let stop = StopFlag::default();
    let stopped = stop.0.clone();

    let hashed = tokio::task::spawn_blocking(move || {
        hash_reader(&mut std::fs::File::open(target)?, &stopped)
    })
    .await
    .map_err(|error| OpError::new("EIO", format!("EIO: cannot hash {path}: {error}")))?;

    hashed
        .map(Value::String)
        .map_err(|error| io_error(error, "hash", &path))
}

/// Raised when the op holding it is dropped, which is how a cancelled op ends: a blocking
/// thread cannot be stopped from outside, so it looks at the flag itself.
#[derive(Default)]
struct StopFlag(Arc<AtomicBool>);

impl Drop for StopFlag {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

const CHUNK: usize = 1024 * 1024;

pub(crate) const MAX_READ: f64 = 64.0 * 1024.0 * 1024.0;

fn hash_reader(reader: &mut impl Read, stopped: &AtomicBool) -> Result<String, std::io::Error> {
    let mut hasher = Sha256::new();
    let mut chunk = vec![0; CHUNK];

    loop {
        if stopped.load(Ordering::Relaxed) {
            return Err(std::io::Error::from(ErrorKind::Interrupted));
        }

        let read = match reader.read(&mut chunk) {
            Ok(0) => break,
            Ok(read) => read,
            Err(error) if error.kind() == ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        };

        hasher.update(&chunk[..read]);
    }

    Ok(hex(&hasher.finalize()))
}

fn sha256(data: &[u8]) -> String {
    hex(&Sha256::digest(data))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub(crate) fn millis(time: SystemTime) -> f64 {
    let (span, sign) = match time.duration_since(SystemTime::UNIX_EPOCH) {
        Ok(after) => (after, 1.0),
        Err(before) => (before.duration(), -1.0),
    };

    // Seconds and nanoseconds apart, so the fraction of a millisecond is not lost.
    sign * (span.as_secs() as f64 * 1000.0 + f64::from(span.subsec_nanos()) / 1_000_000.0)
}

struct OpenOptions {
    read: bool,
    write: bool,
    append: bool,
    create: bool,
    truncate: bool,
    create_new: bool,
}

fn open_options(args: &mut Args) -> Result<OpenOptions, OpError> {
    Ok(OpenOptions {
        read: args.flag(1)?,
        write: args.flag(2)?,
        append: args.flag(3)?,
        create: args.flag(4)?,
        truncate: args.flag(5)?,
        create_new: args.flag(6)?,
    })
}

async fn open(
    resources: Arc<Resources>,
    path: String,
    options: OpenOptions,
) -> Result<Value, OpError> {
    let file = tokio::fs::OpenOptions::new()
        .read(options.read)
        .write(options.write)
        .append(options.append)
        .create(options.create)
        .truncate(options.truncate)
        .create_new(options.create_new)
        .open(&path)
        .await
        .map_err(|error| io_error(error, "open", &path))?;

    Ok(Value::Number(resources.add(Resource::File(file)) as f64))
}

/// The next piece as bytes, or `null` at the end.
async fn read(
    resources: Arc<Resources>,
    id: u64,
    size: usize,
    position: Option<u64>,
) -> Result<Value, OpError> {
    let piece = resources.read(id, size, position).await?;

    Ok(piece.map_or(Value::Null, Value::Bytes))
}

async fn read_all(resources: Arc<Resources>, id: u64) -> Result<Value, OpError> {
    resources.read_all(id).await.map(Value::Bytes)
}

async fn write(resources: Arc<Resources>, id: u64, bytes: Vec<u8>) -> Result<Value, OpError> {
    resources.write(id, bytes).await?;

    Ok(Value::Undefined)
}

/// The file's bytes to the disk, as `FileHandle.sync` does in Node.
async fn sync(resources: Arc<Resources>, id: u64) -> Result<Value, OpError> {
    resources.sync(id).await?;

    Ok(Value::Undefined)
}

/// Bytes as they are to stdout (1) or stderr (2), flushed at once: a program that speaks
/// a binary protocol over its pipes needs every frame out whole. A closed pipe is not the
/// script's error, as with console output.
fn write_raw(fd: usize, bytes: &[u8]) -> Result<Value, OpError> {
    use std::io::Write;

    let written = match fd {
        1 => {
            let mut out = std::io::stdout().lock();

            out.write_all(bytes).and_then(|()| out.flush())
        }
        2 => {
            let mut err = std::io::stderr().lock();

            err.write_all(bytes).and_then(|()| err.flush())
        }
        _ => {
            return Err(OpError::new(
                "EBADF",
                format!("EBADF: nerv writes to 1 and 2, not {fd}"),
            ));
        }
    };

    match written {
        Err(error) if error.kind() != std::io::ErrorKind::BrokenPipe => {
            Err(OpError::new("EIO", format!("EIO: {error}")))
        }
        _ => Ok(Value::Undefined),
    }
}

/// Closing twice is fine: it answers whether this call closed it.
async fn close(resources: Arc<Resources>, id: u64) -> Result<Value, OpError> {
    Ok(Value::Bool(resources.close(id)))
}

/// One HTTP request with redirects followed. It answers once the headers are in; the body
/// stays behind as a resource for JS to read in pieces or all at once.
/// A request as reqwest builds it, from what JS gave.
fn request_of(
    method: &str,
    url: &str,
    headers: Vec<(String, String)>,
) -> Result<reqwest::RequestBuilder, OpError> {
    let method = reqwest::Method::from_bytes(method.as_bytes())
        .map_err(|_| OpError::new("EINVAL", format!("EINVAL: {method} is not an HTTP method")))?;

    let mut request = client()?.request(method, url);

    for (name, value) in headers {
        request = request.header(name, value);
    }

    Ok(request)
}

async fn fetch(
    resources: Arc<Resources>,
    method: String,
    url: String,
    headers: Vec<(String, String)>,
    body: Option<Vec<u8>>,
) -> Result<Value, OpError> {
    let mut request = request_of(&method, &url, headers)?;

    if let Some(body) = body {
        request = request.body(body);
    }

    let response = request
        .send()
        .await
        .map_err(|error| fetch_error(&error, &url))?;

    Ok(response_head(&resources, response))
}

/// Starts a request whose body JS writes in pieces: gives `{ upload, pending }`, the id to
/// write the body to (and close at its end), and the id that `net.fetchFinish` waits on for
/// the response. The request goes out while the body is still being written.
async fn fetch_start(
    resources: Arc<Resources>,
    method: String,
    url: String,
    headers: Vec<(String, String)>,
) -> Result<Value, OpError> {
    let (upload, body) =
        http_body_util::channel::Channel::<bytes::Bytes, std::convert::Infallible>::new(8);
    let request = request_of(&method, &url, headers)?.body(reqwest::Body::wrap(body));

    let sending = tokio::spawn(async move {
        request
            .send()
            .await
            .map_err(|error| fetch_error(&error, &url))
    });

    let upload = resources.add(Resource::Outgoing(upload));
    let pending = resources.add(Resource::Pending(crate::resources::Sending(Some(sending))));

    Ok(Value::Object(vec![
        ("upload".into(), Value::Number(upload as f64)),
        ("pending".into(), Value::Number(pending as f64)),
    ]))
}

async fn fetch_finish(resources: Arc<Resources>, pending: u64) -> Result<Value, OpError> {
    let sending = resources.take_pending(pending).await?;

    resources.close(pending);

    // A finish that is cancelled (the signal aborted) stops the request with it.
    let _stop = crate::resources::AbortOnDrop(sending.abort_handle());
    let response = sending
        .await
        .map_err(|error| OpError::new("EIO", format!("EIO: the request failed: {error}")))??;

    Ok(response_head(&resources, response))
}

/// What JS gets of a response: its head, and the id its body is read from.
fn response_head(resources: &Resources, response: reqwest::Response) -> Value {
    let status = response.status();
    let final_url = response.url().to_string();
    let headers = response
        .headers()
        .iter()
        .map(|(name, value)| {
            Value::Array(vec![
                Value::String(name.as_str().to_string()),
                Value::String(String::from_utf8_lossy(value.as_bytes()).into_owned()),
            ])
        })
        .collect();
    let status_text = status.canonical_reason().unwrap_or_default().to_string();
    let body = resources.add(Resource::Body(response));

    Value::Object(vec![
        ("status".into(), Value::Number(f64::from(status.as_u16()))),
        ("statusText".into(), Value::String(status_text)),
        ("url".into(), Value::String(final_url)),
        ("headers".into(), Value::Array(headers)),
        ("body".into(), Value::Number(body as f64)),
    ])
}

/// The one HTTP client, made on the first fetch and shared by all of them.
fn client() -> Result<&'static reqwest::Client, OpError> {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();

    if let Some(client) = CLIENT.get() {
        return Ok(client);
    }

    // It only fails when a provider is already installed, which is just as good.
    let _ = rustls::crypto::ring::default_provider().install_default();

    let client = reqwest::Client::builder()
        .build()
        .map_err(|error| fetch_error(&error, "the HTTP client"))?;

    Ok(CLIENT.get_or_init(|| client))
}

pub(crate) fn fetch_error(error: &reqwest::Error, url: &str) -> OpError {
    let mut message = error.to_string();
    let mut source = std::error::Error::source(error);
    let mut io_kind = None;

    while let Some(cause) = source {
        message = format!("{message}: {cause}");

        if let Some(io) = cause.downcast_ref::<std::io::Error>() {
            io_kind = Some(io.kind());
        }

        source = cause.source();
    }

    let code = match io_kind {
        _ if error.is_builder() => "EINVAL",
        _ if error.is_timeout() => "ETIMEDOUT",
        _ if error.is_redirect() => "ERR_TOO_MANY_REDIRECTS",
        _ if message.contains("dns error") => "ENOTFOUND",
        Some(ErrorKind::ConnectionRefused) => "ECONNREFUSED",
        Some(ErrorKind::ConnectionReset) => "ECONNRESET",
        Some(ErrorKind::ConnectionAborted) => "ECONNABORTED",
        Some(ErrorKind::TimedOut) => "ETIMEDOUT",
        _ => "EIO",
    };

    OpError::new(code, format!("{code}: cannot fetch {url}: {message}"))
}

/// Node's error codes, so code written for Node checks `error.code` the same way.
/// The op the event loop does not count when it decides whether the program is done.
pub(crate) const BACKGROUND_OP: &str = "process.signalNext";

pub(crate) fn io_error(
    error: std::io::Error,
    action: &str,
    path: impl std::fmt::Display,
) -> OpError {
    let code = match error.kind() {
        ErrorKind::NotFound => "ENOENT",
        ErrorKind::PermissionDenied => "EACCES",
        ErrorKind::AlreadyExists => "EEXIST",
        ErrorKind::IsADirectory => "EISDIR",
        ErrorKind::NotADirectory => "ENOTDIR",
        ErrorKind::DirectoryNotEmpty => "ENOTEMPTY",
        ErrorKind::CrossesDevices => "EXDEV",
        ErrorKind::InvalidInput => "EINVAL",
        ErrorKind::InvalidData => "EILSEQ",
        _ => "EIO",
    };

    OpError::new(code, format!("{code}: cannot {action} {path}: {error}"))
}

#[cfg(test)]
mod tests {
    use std::io::{Error, ErrorKind};

    use super::*;

    #[test]
    fn io_errors_get_node_codes_and_a_readable_message() {
        let codes = [
            (ErrorKind::NotFound, "ENOENT"),
            (ErrorKind::PermissionDenied, "EACCES"),
            (ErrorKind::AlreadyExists, "EEXIST"),
            (ErrorKind::IsADirectory, "EISDIR"),
            (ErrorKind::NotADirectory, "ENOTDIR"),
            (ErrorKind::DirectoryNotEmpty, "ENOTEMPTY"),
            (ErrorKind::CrossesDevices, "EXDEV"),
            (ErrorKind::InvalidInput, "EINVAL"),
            (ErrorKind::BrokenPipe, "EIO"),
        ];

        for (kind, code) in codes {
            let error = io_error(Error::from(kind), "stat", "/x");

            assert_eq!(error.code.as_deref(), Some(code));
            assert!(
                error
                    .message
                    .starts_with(&format!("{code}: cannot stat /x: "))
            );
        }
    }

    /// Raises the flag once it has given `before` chunks.
    struct Raising<'a> {
        before: usize,
        given: usize,
        flag: &'a AtomicBool,
    }

    impl Read for Raising<'_> {
        fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
            self.given += 1;

            if self.given == self.before {
                self.flag.store(true, Ordering::Relaxed);
            }

            buffer[0] = 1;

            Ok(1)
        }
    }

    #[test]
    fn hashing_stops_at_the_next_chunk_once_the_flag_is_up() {
        let flag = AtomicBool::new(false);
        let mut reader = Raising {
            before: 3,
            given: 0,
            flag: &flag,
        };

        let error = hash_reader(&mut reader, &flag).expect_err("the hash stops");

        assert_eq!(error.kind(), ErrorKind::Interrupted);
        assert_eq!(reader.given, 3);

        let stop = StopFlag::default();
        let raised = stop.0.clone();

        drop(stop);
        assert!(raised.load(Ordering::Relaxed));
    }

    #[test]
    fn times_survive_the_trip_through_milliseconds() {
        for ms in [0.0, 1_600_000_000_000.5, 1_234.25, -1_500.0, -0.5] {
            assert_eq!(millis(crate::files::system_time(ms)), ms);
        }
    }
}
