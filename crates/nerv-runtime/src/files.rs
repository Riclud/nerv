//! The file system calls of `nerv:fs`, written once as plain blocking functions. An op runs
//! one on a blocking thread of Tokio, which is all `tokio::fs` does too; `node:fs` calls the
//! same one at once for its `*Sync` functions, which block as they do in Node.

use std::fs::{FileTimes, Metadata};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use nerv_engine::{OpError, Value};

use crate::ops::{Args, MAX_READ, io_error, millis};

/// A file call with its arguments taken, ready to run where the caller wants.
pub type FileCall = Box<dyn FnOnce() -> Result<Value, OpError> + Send>;

/// The call for the op `name`, or `None` when it is not a file call.
pub fn call(name: &str, args: &mut Args) -> Option<Result<FileCall, OpError>> {
    let call: Result<FileCall, OpError> = match name {
        "fs.readText" => args.path(0).map(|path| boxed(move || read_text(&path))),
        "fs.readBytes" => args.path(0).map(|path| boxed(move || read_bytes(&path))),
        "fs.readMany" => args.paths(0).map(|paths| boxed(move || read_many(&paths))),
        "fs.writeMany" => args
            .writes(0)
            .map(|writes| boxed(move || write_many(&writes))),
        "fs.readAt" => args
            .path(0)
            .and_then(|path| {
                Ok((
                    path,
                    args.position(1)?.unwrap_or(0),
                    args.count(2)?.min(MAX_READ as usize),
                ))
            })
            .map(|(path, at, size)| boxed(move || read_at(&path, at, size))),
        "fs.writeText" => args
            .path(0)
            .and_then(|path| Ok((path, args.string(1)?)))
            .map(|(path, text)| boxed(move || write(&path, text.as_bytes(), false))),
        "fs.writeBytes" => args
            .path(0)
            .and_then(|path| Ok((path, args.bytes(1)?)))
            .map(|(path, bytes)| boxed(move || write(&path, &bytes, false))),
        "fs.appendText" => args
            .path(0)
            .and_then(|path| Ok((path, args.text_or_bytes(1)?)))
            .map(|(path, bytes)| boxed(move || write(&path, &bytes, true))),
        "fs.stat" => args.path(0).map(|path| boxed(move || stat(&path, true))),
        "fs.lstat" => args.path(0).map(|path| boxed(move || stat(&path, false))),
        "fs.readDir" => args.path(0).map(|path| boxed(move || read_dir(&path))),
        "fs.mkdir" => args
            .path(0)
            .and_then(|path| Ok((path, args.flag(1)?)))
            .map(|(path, recursive)| boxed(move || make_dir(&path, recursive))),
        "fs.remove" => args
            .path(0)
            .and_then(|path| Ok((path, args.flag(1)?)))
            .map(|(path, recursive)| boxed(move || remove(&path, recursive))),
        "fs.removeMany" => args
            .paths(0)
            .and_then(|paths| Ok((paths, args.flag(1)?)))
            .map(|(paths, recursive)| boxed(move || remove_many(&paths, recursive))),
        "fs.rename" => args
            .path(0)
            .and_then(|from| Ok((from, args.path(1)?)))
            .map(|(from, to)| boxed(move || rename(&from, &to))),
        "fs.copyFile" => args
            .path(0)
            .and_then(|from| Ok((from, args.path(1)?)))
            .map(|(from, to)| boxed(move || copy_file(&from, &to))),
        "fs.copyMany" => args
            .path_pairs(0)
            .map(|pairs| boxed(move || copy_many(&pairs))),
        "fs.symlink" => args
            .path(0)
            .and_then(|target| Ok((target, args.path(1)?)))
            .map(|(target, link)| boxed(move || symlink(&target, &link))),
        "fs.readLink" => args.path(0).map(|path| boxed(move || read_link(&path))),
        "fs.exists" => args.path(0).map(|path| boxed(move || Ok(exists(&path)))),
        "fs.setTimes" => args
            .path(0)
            .and_then(|path| Ok((path, args.number(1)?, args.number(2)?)))
            .map(|(path, atime, mtime)| boxed(move || set_times(&path, atime, mtime))),
        "fs.realPath" => args.path(0).map(|path| boxed(move || real_path(&path))),
        "fs.chmod" => args
            .path(0)
            .and_then(|path| Ok((path, args.number(1)?)))
            .map(|(path, mode)| boxed(move || chmod(&path, mode as u32))),
        _ => return None,
    };

    Some(call)
}

fn boxed(call: impl FnOnce() -> Result<Value, OpError> + Send + 'static) -> FileCall {
    Box::new(call)
}

fn read_text(path: &Path) -> Result<Value, OpError> {
    let text =
        std::fs::read_to_string(path).map_err(|error| io_error(error, "read", path.display()))?;

    Ok(Value::String(text))
}

fn read_bytes(path: &Path) -> Result<Value, OpError> {
    let bytes = std::fs::read(path).map_err(|error| io_error(error, "read", path.display()))?;

    Ok(Value::Bytes(bytes))
}

/// Many files read in one op; the answers come in the order of the paths.
fn read_many(paths: &[PathBuf]) -> Result<Value, OpError> {
    paths
        .iter()
        .map(|path| read_bytes(path))
        .collect::<Result<Vec<_>, _>>()
        .map(Value::Array)
}

/// Up to `size` bytes from `at`, fewer at the end of the file. The file is opened for this
/// read alone, so nothing is shared between reads.
fn read_at(path: &Path, at: u64, size: usize) -> Result<Value, OpError> {
    use std::io::{Read, Seek, SeekFrom};

    let fail = |error| io_error(error, "read", path.display());
    let mut file = std::fs::File::open(path).map_err(fail)?;

    file.seek(SeekFrom::Start(at)).map_err(fail)?;

    let mut bytes = vec![0; size];
    let mut filled = 0;

    while filled < size {
        let read = file.read(&mut bytes[filled..]).map_err(fail)?;

        if read == 0 {
            break;
        }

        filled += read;
    }

    bytes.truncate(filled);

    Ok(Value::Bytes(bytes))
}

fn write(path: &Path, bytes: &[u8], append: bool) -> Result<Value, OpError> {
    if !append {
        std::fs::write(path, bytes).map_err(|error| io_error(error, "write", path.display()))?;

        return Ok(Value::Undefined);
    }

    let appended = std::fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open(path)
        .and_then(|mut file| file.write_all(bytes));

    appended.map_err(|error| io_error(error, "append to", path.display()))?;

    Ok(Value::Undefined)
}

/// Many files written in one op, in the order given.
fn write_many(writes: &[(PathBuf, Vec<u8>)]) -> Result<Value, OpError> {
    for (path, bytes) in writes {
        write(path, bytes, false)?;
    }

    Ok(Value::Undefined)
}

fn stat(path: &Path, follow: bool) -> Result<Value, OpError> {
    let metadata = if follow {
        std::fs::metadata(path)
    } else {
        std::fs::symlink_metadata(path)
    }
    .map_err(|error| io_error(error, "stat", path.display()))?;

    stat_value(&metadata).map_err(|error| io_error(error, "stat", path.display()))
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

fn read_dir(path: &Path) -> Result<Value, OpError> {
    let failed = |error| io_error(error, "read directory", path.display());
    let dir = std::fs::read_dir(path).map_err(failed)?;
    let mut entries = Vec::new();

    for entry in dir {
        let entry = entry.map_err(failed)?;
        // The type of the link itself, not of what it points at.
        let kind = entry.file_type().map_err(failed)?;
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

fn make_dir(path: &Path, recursive: bool) -> Result<Value, OpError> {
    let made = if recursive {
        std::fs::create_dir_all(path)
    } else {
        std::fs::create_dir(path)
    };

    made.map_err(|error| io_error(error, "create directory", path.display()))?;

    Ok(Value::Undefined)
}

fn remove(path: &Path, recursive: bool) -> Result<Value, OpError> {
    let failed = |error| io_error(error, "remove", path.display());
    // The link itself is removed, never what it points at.
    let kind = std::fs::symlink_metadata(path).map_err(failed)?.file_type();

    let removed = match (kind.is_dir(), recursive) {
        (true, true) => std::fs::remove_dir_all(path),
        (true, false) => std::fs::remove_dir(path),
        (false, _) => std::fs::remove_file(path),
    };

    removed.map_err(failed)?;

    Ok(Value::Undefined)
}

/// Many paths removed in one op, in the order given.
fn remove_many(paths: &[PathBuf], recursive: bool) -> Result<Value, OpError> {
    for path in paths {
        remove(path, recursive)?;
    }

    Ok(Value::Undefined)
}

fn rename(from: &Path, to: &Path) -> Result<Value, OpError> {
    std::fs::rename(from, to).map_err(|error| {
        io_error(
            error,
            "rename",
            format!("{} to {}", from.display(), to.display()),
        )
    })?;

    Ok(Value::Undefined)
}

fn copy_file(from: &Path, to: &Path) -> Result<Value, OpError> {
    std::fs::copy(from, to).map_err(|error| {
        io_error(
            error,
            "copy",
            format!("{} to {}", from.display(), to.display()),
        )
    })?;

    Ok(Value::Undefined)
}

/// Many copies in one op, in the order given.
fn copy_many(pairs: &[(PathBuf, PathBuf)]) -> Result<Value, OpError> {
    for (from, to) in pairs {
        copy_file(from, to)?;
    }

    Ok(Value::Undefined)
}

#[cfg(unix)]
fn symlink(target: &Path, link: &Path) -> Result<Value, OpError> {
    std::os::unix::fs::symlink(target, link).map_err(|error| {
        io_error(
            error,
            "link",
            format!("{} to {}", target.display(), link.display()),
        )
    })?;

    Ok(Value::Undefined)
}

#[cfg(windows)]
fn symlink(target: &Path, link: &Path) -> Result<Value, OpError> {
    let made = if std::fs::metadata(target).is_ok_and(|metadata| metadata.is_dir()) {
        std::os::windows::fs::symlink_dir(target, link)
    } else {
        std::os::windows::fs::symlink_file(target, link)
    };

    made.map_err(|error| {
        io_error(
            error,
            "link",
            format!("{} to {}", target.display(), link.display()),
        )
    })?;

    Ok(Value::Undefined)
}

fn read_link(path: &Path) -> Result<Value, OpError> {
    let target = std::fs::read_link(path)
        .map_err(|error| io_error(error, "read the link", path.display()))?;

    Ok(Value::String(target.to_string_lossy().into_owned()))
}

fn exists(path: &Path) -> Value {
    // An answer that cannot be found out (no permission to look) counts as "not there".
    Value::Bool(std::fs::exists(path).unwrap_or(false))
}

fn set_times(path: &Path, atime_ms: f64, mtime_ms: f64) -> Result<Value, OpError> {
    let times = FileTimes::new()
        .set_accessed(system_time(atime_ms))
        .set_modified(system_time(mtime_ms));

    std::fs::File::open(path)
        .and_then(|file| file.set_times(times))
        .map_err(|error| io_error(error, "set times of", path.display()))?;

    Ok(Value::Undefined)
}

pub(crate) fn system_time(ms: f64) -> SystemTime {
    let seconds = (ms / 1000.0).floor();
    let rest = Duration::from_nanos(((ms - seconds * 1000.0) * 1_000_000.0).round() as u64);
    let whole = Duration::from_secs(seconds.abs() as u64);

    if seconds < 0.0 {
        return SystemTime::UNIX_EPOCH - whole + rest;
    }

    SystemTime::UNIX_EPOCH + whole + rest
}

fn real_path(path: &Path) -> Result<Value, OpError> {
    let real =
        std::fs::canonicalize(path).map_err(|error| io_error(error, "resolve", path.display()))?;

    Ok(Value::String(real.to_string_lossy().into_owned()))
}

#[cfg(unix)]
fn chmod(path: &Path, mode: u32) -> Result<Value, OpError> {
    use std::os::unix::fs::PermissionsExt;

    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
        .map_err(|error| io_error(error, "change the mode of", path.display()))?;

    Ok(Value::Undefined)
}

#[cfg(not(unix))]
fn chmod(_path: &Path, _mode: u32) -> Result<Value, OpError> {
    Ok(Value::Undefined)
}
