//! What Node's `os` tells about the machine: memory, uptime, load, the kernel and the user.

use std::ffi::CStr;

use nerv_engine::{OpError, Value};

/// A line of a /proc file such as `MemTotal:  16384 kB`, as bytes.
fn meminfo(text: &str, key: &str) -> f64 {
    let kilobytes = text
        .lines()
        .find_map(|line| line.strip_prefix(key)?.strip_prefix(':'))
        .and_then(|rest| rest.split_whitespace().next())
        .and_then(|number| number.parse::<f64>().ok());

    kilobytes.unwrap_or(0.0) * 1024.0
}

fn first_numbers(path: &str, count: usize) -> Vec<Value> {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let mut numbers: Vec<Value> = text
        .split_whitespace()
        .take(count)
        .map(|part| Value::Number(part.parse().unwrap_or(0.0)))
        .collect();

    numbers.resize(count, Value::Number(0.0));

    numbers
}

fn field(bytes: &[libc::c_char]) -> String {
    // SAFETY: the kernel fills each utsname field with a NUL-terminated string.
    unsafe { CStr::from_ptr(bytes.as_ptr()) }
        .to_string_lossy()
        .into_owned()
}

/// Total and available memory in bytes; libuv's free memory is MemAvailable as well.
pub fn memory() -> Value {
    let text = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();

    Value::Array(vec![
        Value::Number(meminfo(&text, "MemTotal")),
        Value::Number(meminfo(&text, "MemAvailable")),
    ])
}

pub fn uptime() -> Value {
    first_numbers("/proc/uptime", 1).remove(0)
}

pub fn load_average() -> Value {
    Value::Array(first_numbers("/proc/loadavg", 3))
}

/// `release`, `version` and `machine` of the kernel.
pub fn kernel() -> Result<Value, OpError> {
    // SAFETY: utsname is plain bytes, and uname fills it.
    let mut name: libc::utsname = unsafe { std::mem::zeroed() };

    if unsafe { libc::uname(&mut name) } != 0 {
        return Err(OpError::new(
            "EIO",
            "EIO: cannot ask the kernel for its name",
        ));
    }

    Ok(Value::Object(vec![
        ("release".into(), Value::String(field(&name.release))),
        ("version".into(), Value::String(field(&name.version))),
        ("machine".into(), Value::String(field(&name.machine))),
    ]))
}

/// The current user from the password database.
pub fn user() -> Value {
    // SAFETY: getpwuid gives a pointer to static data, read at once, or null.
    let (uid, entry) = unsafe {
        let uid = libc::getuid();

        (uid, libc::getpwuid(uid))
    };

    let text = |pointer: *const libc::c_char| {
        if pointer.is_null() {
            return Value::String(String::new());
        }

        // SAFETY: a non-null passwd string is NUL-terminated.
        Value::String(
            unsafe { CStr::from_ptr(pointer) }
                .to_string_lossy()
                .into_owned(),
        )
    };

    let (name, home, shell) = if entry.is_null() {
        (
            Value::String(String::new()),
            Value::String(String::new()),
            Value::Null,
        )
    } else {
        // SAFETY: checked non-null just above.
        let entry = unsafe { &*entry };

        (
            text(entry.pw_name),
            text(entry.pw_dir),
            text(entry.pw_shell),
        )
    };

    Value::Object(vec![
        ("uid".into(), Value::Number(uid as f64)),
        // SAFETY: getgid cannot fail.
        (
            "gid".into(),
            Value::Number(unsafe { libc::getgid() } as f64),
        ),
        ("username".into(), name),
        ("homedir".into(), home),
        ("shell".into(), shell),
    ])
}
