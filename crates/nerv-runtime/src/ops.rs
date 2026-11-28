//! The ops the runtime answers. Each one is a future on Tokio's threads; JS never waits for
//! it, the loop hands the result back once it is there.

use std::cell::RefCell;
use std::fs::{FileTimes, Metadata};
use std::future::Future;
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant, SystemTime};

use nerv_engine::{OpError, SyncOps, Value};
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;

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

    let future: OpFuture = match name {
        "fs.readText" => Box::pin(read_text(args.string(0)?)),
        "fs.readBytes" => Box::pin(read_bytes(args.string(0)?)),
        "fs.writeText" => Box::pin(write_text(args.string(0)?, args.string(1)?)),
        "fs.writeBytes" => Box::pin(write_bytes(args.string(0)?, args.bytes(1)?)),
        "fs.appendText" => Box::pin(append_text(args.string(0)?, args.string(1)?)),
        "fs.stat" => Box::pin(stat(args.string(0)?, true)),
        "fs.lstat" => Box::pin(stat(args.string(0)?, false)),
        "fs.readDir" => Box::pin(read_dir(args.string(0)?)),
        "fs.mkdir" => Box::pin(make_dir(args.string(0)?, args.flag(1)?)),
        "fs.remove" => Box::pin(remove(args.string(0)?, args.flag(1)?)),
        "fs.rename" => Box::pin(rename(args.string(0)?, args.string(1)?)),
        "fs.copyFile" => Box::pin(copy_file(args.string(0)?, args.string(1)?)),
        "fs.exists" => Box::pin(exists(args.string(0)?)),
        "fs.setTimes" => Box::pin(set_times(args.string(0)?, args.number(1)?, args.number(2)?)),
        "fs.realPath" => Box::pin(real_path(args.string(0)?)),
        "fs.open" => Box::pin(open(resources, args.string(0)?, open_options(&mut args)?)),
        "res.read" => Box::pin(read(resources, args.id(0)?, args.size(1)?)),
        "res.readAll" => Box::pin(read_all(resources, args.id(0)?)),
        "res.write" => Box::pin(write(resources, args.id(0)?, args.text_or_bytes(1)?)),
        "res.close" => Box::pin(close(resources, args.id(0)?)),
        "hash.sha256File" => Box::pin(sha256_file(args.string(0)?)),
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
        })
    }

    /// A host for a test file under `nerv test`.
    pub fn for_tests(script: &Path) -> Result<Self, RunError> {
        Ok(Self {
            testing: true,
            ..Self::new(script, Vec::new())?
        })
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

        match name {
            "process.args" => Ok(strings(&self.args)),
            "process.execPath" => Ok(path_value(&self.exec_path)),
            "process.scriptPath" => Ok(path_value(&self.script_path)),
            "process.env" => Ok(environment()),
            "process.cwd" => cwd(),
            "process.platform" => Ok(platform()),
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
struct Args<'a> {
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

    fn string(&mut self, index: usize) -> Result<String, OpError> {
        match self.take(index) {
            Value::String(text) => Ok(text),
            _ => Err(self.wrong(index, "a string")),
        }
    }

    fn bytes(&mut self, index: usize) -> Result<Vec<u8>, OpError> {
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
    fn text_or_bytes(&mut self, index: usize) -> Result<Vec<u8>, OpError> {
        match self.take(index) {
            Value::String(text) => Ok(text.into_bytes()),
            Value::Bytes(bytes) => Ok(bytes),
            _ => Err(self.wrong(index, "a string or a Uint8Array")),
        }
    }

    fn flag(&mut self, index: usize) -> Result<bool, OpError> {
        match self.take(index) {
            Value::Bool(flag) => Ok(flag),
            _ => Err(self.wrong(index, "a boolean")),
        }
    }

    fn number(&mut self, index: usize) -> Result<f64, OpError> {
        match self.take(index) {
            Value::Number(number) if number.is_finite() => Ok(number),
            _ => Err(self.wrong(index, "a finite number")),
        }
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

async fn read_text(path: String) -> Result<Value, OpError> {
    let text = tokio::fs::read_to_string(&path)
        .await
        .map_err(|error| io_error(error, "read", &path))?;

    Ok(Value::String(text))
}

async fn read_bytes(path: String) -> Result<Value, OpError> {
    let bytes = tokio::fs::read(&path)
        .await
        .map_err(|error| io_error(error, "read", &path))?;

    Ok(Value::Bytes(bytes))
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

const MAX_READ: f64 = 64.0 * 1024.0 * 1024.0;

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

async fn write_text(path: String, text: String) -> Result<Value, OpError> {
    write_bytes(path, text.into_bytes()).await
}

async fn write_bytes(path: String, bytes: Vec<u8>) -> Result<Value, OpError> {
    tokio::fs::write(&path, bytes)
        .await
        .map_err(|error| io_error(error, "write", &path))?;

    Ok(Value::Undefined)
}

async fn append_text(path: String, text: String) -> Result<Value, OpError> {
    let appended = async {
        let mut file = tokio::fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(&path)
            .await?;

        file.write_all(text.as_bytes()).await?;
        file.flush().await
    };

    appended
        .await
        .map_err(|error| io_error(error, "append to", &path))?;

    Ok(Value::Undefined)
}

async fn stat(path: String, follow: bool) -> Result<Value, OpError> {
    let metadata = if follow {
        tokio::fs::metadata(&path).await
    } else {
        tokio::fs::symlink_metadata(&path).await
    }
    .map_err(|error| io_error(error, "stat", &path))?;

    stat_value(&metadata).map_err(|error| io_error(error, "stat", &path))
}

fn stat_value(metadata: &Metadata) -> Result<Value, std::io::Error> {
    let kind = metadata.file_type();
    // Not every file system records when a file was made.
    let birthtime = metadata
        .created()
        .map_or(Value::Null, |time| Value::Number(millis(time)));

    Ok(Value::Object(vec![
        ("size".into(), Value::Number(metadata.len() as f64)),
        ("isFile".into(), Value::Bool(kind.is_file())),
        ("isDirectory".into(), Value::Bool(kind.is_dir())),
        ("isSymlink".into(), Value::Bool(kind.is_symlink())),
        (
            "mtimeMs".into(),
            Value::Number(millis(metadata.modified()?)),
        ),
        (
            "atimeMs".into(),
            Value::Number(millis(metadata.accessed()?)),
        ),
        ("birthtimeMs".into(), birthtime),
        ("mode".into(), Value::Number(mode(metadata))),
    ]))
}

#[cfg(unix)]
fn mode(metadata: &Metadata) -> f64 {
    use std::os::unix::fs::MetadataExt;

    f64::from(metadata.mode())
}

#[cfg(not(unix))]
fn mode(_metadata: &Metadata) -> f64 {
    0.0
}

fn millis(time: SystemTime) -> f64 {
    let (span, sign) = match time.duration_since(SystemTime::UNIX_EPOCH) {
        Ok(after) => (after, 1.0),
        Err(before) => (before.duration(), -1.0),
    };

    // Seconds and nanoseconds apart, so the fraction of a millisecond is not lost.
    sign * (span.as_secs() as f64 * 1000.0 + f64::from(span.subsec_nanos()) / 1_000_000.0)
}

async fn read_dir(path: String) -> Result<Value, OpError> {
    let failed = |error| io_error(error, "read directory", &path);
    let mut dir = tokio::fs::read_dir(&path).await.map_err(failed)?;
    let mut entries = Vec::new();

    while let Some(entry) = dir.next_entry().await.map_err(failed)? {
        // The type of the link itself, not of what it points at.
        let kind = entry.file_type().await.map_err(failed)?;
        let name = entry.file_name().to_string_lossy().into_owned();

        entries.push((name, kind));
    }

    entries.sort_by(|(left, _), (right, _)| left.cmp(right));

    let items = entries
        .into_iter()
        .map(|(name, kind)| {
            Value::Object(vec![
                ("name".into(), Value::String(name)),
                ("isFile".into(), Value::Bool(kind.is_file())),
                ("isDirectory".into(), Value::Bool(kind.is_dir())),
                ("isSymlink".into(), Value::Bool(kind.is_symlink())),
            ])
        })
        .collect();

    Ok(Value::Array(items))
}

async fn make_dir(path: String, recursive: bool) -> Result<Value, OpError> {
    let made = if recursive {
        tokio::fs::create_dir_all(&path).await
    } else {
        tokio::fs::create_dir(&path).await
    };

    made.map_err(|error| io_error(error, "create directory", &path))?;

    Ok(Value::Undefined)
}

async fn remove(path: String, recursive: bool) -> Result<Value, OpError> {
    let failed = |error| io_error(error, "remove", &path);
    // The link itself is removed, never what it points at.
    let kind = tokio::fs::symlink_metadata(&path)
        .await
        .map_err(failed)?
        .file_type();

    let removed = match (kind.is_dir(), recursive) {
        (true, true) => tokio::fs::remove_dir_all(&path).await,
        (true, false) => tokio::fs::remove_dir(&path).await,
        (false, _) => tokio::fs::remove_file(&path).await,
    };

    removed.map_err(failed)?;

    Ok(Value::Undefined)
}

async fn rename(from: String, to: String) -> Result<Value, OpError> {
    tokio::fs::rename(&from, &to)
        .await
        .map_err(|error| io_error(error, "rename", &format!("{from} to {to}")))?;

    Ok(Value::Undefined)
}

async fn copy_file(from: String, to: String) -> Result<Value, OpError> {
    tokio::fs::copy(&from, &to)
        .await
        .map_err(|error| io_error(error, "copy", &format!("{from} to {to}")))?;

    Ok(Value::Undefined)
}

async fn exists(path: String) -> Result<Value, OpError> {
    // An answer that cannot be found out (no permission to look) counts as "not there".
    let found = tokio::fs::try_exists(&path).await.unwrap_or(false);

    Ok(Value::Bool(found))
}

async fn set_times(path: String, atime_ms: f64, mtime_ms: f64) -> Result<Value, OpError> {
    let target = path.clone();
    let times = FileTimes::new()
        .set_accessed(system_time(atime_ms))
        .set_modified(system_time(mtime_ms));

    // Tokio has no call for this, so it takes a blocking thread.
    let set = tokio::task::spawn_blocking(move || std::fs::File::open(target)?.set_times(times))
        .await
        .map_err(|error| {
            OpError::new("EIO", format!("EIO: cannot set times of {path}: {error}"))
        })?;

    set.map_err(|error| io_error(error, "set times of", &path))?;

    Ok(Value::Undefined)
}

fn system_time(ms: f64) -> SystemTime {
    let seconds = (ms / 1000.0).floor();
    let rest = Duration::from_nanos(((ms - seconds * 1000.0) * 1_000_000.0).round() as u64);
    let whole = Duration::from_secs(seconds.abs() as u64);

    if seconds < 0.0 {
        return SystemTime::UNIX_EPOCH - whole + rest;
    }

    SystemTime::UNIX_EPOCH + whole + rest
}

async fn real_path(path: String) -> Result<Value, OpError> {
    let real = tokio::fs::canonicalize(&path)
        .await
        .map_err(|error| io_error(error, "resolve", &path))?;

    Ok(Value::String(real.to_string_lossy().into_owned()))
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
async fn read(resources: Arc<Resources>, id: u64, size: usize) -> Result<Value, OpError> {
    let piece = resources.read(id, size).await?;

    Ok(piece.map_or(Value::Null, Value::Bytes))
}

async fn read_all(resources: Arc<Resources>, id: u64) -> Result<Value, OpError> {
    resources.read_all(id).await.map(Value::Bytes)
}

async fn write(resources: Arc<Resources>, id: u64, bytes: Vec<u8>) -> Result<Value, OpError> {
    resources.write(id, bytes).await?;

    Ok(Value::Undefined)
}

/// Closing twice is fine: it answers whether this call closed it.
async fn close(resources: Arc<Resources>, id: u64) -> Result<Value, OpError> {
    Ok(Value::Bool(resources.close(id)))
}

/// One HTTP request with redirects followed. It answers once the headers are in; the body
/// stays behind as a resource for JS to read in pieces or all at once.
async fn fetch(
    resources: Arc<Resources>,
    method: String,
    url: String,
    headers: Vec<(String, String)>,
    body: Option<Vec<u8>>,
) -> Result<Value, OpError> {
    let failed = |error: reqwest::Error| fetch_error(&error, &url);
    let method = reqwest::Method::from_bytes(method.as_bytes())
        .map_err(|_| OpError::new("EINVAL", format!("EINVAL: {method} is not an HTTP method")))?;

    let mut request = client()?.request(method, &url);

    for (name, value) in headers {
        request = request.header(name, value);
    }

    if let Some(body) = body {
        request = request.body(body);
    }

    let response = request.send().await.map_err(failed)?;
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

    Ok(Value::Object(vec![
        ("status".into(), Value::Number(f64::from(status.as_u16()))),
        ("statusText".into(), Value::String(status_text)),
        ("url".into(), Value::String(final_url)),
        ("headers".into(), Value::Array(headers)),
        ("body".into(), Value::Number(body as f64)),
    ]))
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
pub(crate) fn io_error(error: std::io::Error, action: &str, path: &str) -> OpError {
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
            assert_eq!(millis(system_time(ms)), ms);
        }
    }
}
