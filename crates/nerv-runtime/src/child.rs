//! Programs started from a script. Each pipe is a resource, read or written in pieces like a
//! file; the child itself is one too, waited on or killed. `spawnSync` runs one to the end on
//! the JS thread, as Bun's and Node's do.

use std::process::Stdio;
use std::sync::Arc;

use nerv_engine::{OpError, Value};

use crate::resources::{Resource, Resources};

/// How a script starts a program.
pub struct Spawn {
    pub program: String,
    pub args: Vec<String>,
    pub cwd: Option<String>,
    /// The whole environment when given; the script's own otherwise.
    pub env: Option<Vec<(String, String)>>,
    pub stdin: Pipe,
    pub stdout: Pipe,
    pub stderr: Pipe,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Pipe {
    Piped,
    Inherit,
    Ignore,
}

impl Pipe {
    pub fn parse(name: &str) -> Result<Self, OpError> {
        match name {
            "pipe" => Ok(Self::Piped),
            "inherit" => Ok(Self::Inherit),
            "ignore" => Ok(Self::Ignore),
            _ => Err(OpError::new(
                "EINVAL",
                format!("EINVAL: {name} is not pipe, inherit or ignore"),
            )),
        }
    }

    fn stdio(self) -> Stdio {
        match self {
            Self::Piped => Stdio::piped(),
            Self::Inherit => Stdio::inherit(),
            Self::Ignore => Stdio::null(),
        }
    }
}

fn spawn_error(error: std::io::Error, program: &str) -> OpError {
    crate::ops::io_error(error, "run", program)
}

fn command(spawn: &Spawn) -> std::process::Command {
    let mut command = std::process::Command::new(&spawn.program);

    command
        .args(&spawn.args)
        .stdin(spawn.stdin.stdio())
        .stdout(spawn.stdout.stdio())
        .stderr(spawn.stderr.stdio());

    if let Some(cwd) = &spawn.cwd {
        command.current_dir(cwd);
    }

    if let Some(env) = &spawn.env {
        command
            .env_clear()
            .envs(env.iter().map(|(name, value)| (name, value)));
    }

    command
}

/// Starts the program and gives `{ pid, child, stdin, stdout, stderr }`, the pipes as ids or
/// null. It must be called on Tokio, which watches the child.
pub fn start(resources: &Arc<Resources>, spawn: &Spawn) -> Result<Value, OpError> {
    let mut child = tokio::process::Command::from(command(spawn))
        .spawn()
        .map_err(|error| spawn_error(error, &spawn.program))?;

    let pid = child
        .id()
        .map_or(Value::Null, |pid| Value::Number(f64::from(pid)));
    let stdin = child
        .stdin
        .take()
        .map(|pipe| resources.add(Resource::ChildIn(pipe)));
    let stdout = child
        .stdout
        .take()
        .map(|pipe| resources.add(Resource::ChildOut(pipe)));
    let stderr = child
        .stderr
        .take()
        .map(|pipe| resources.add(Resource::ChildErr(pipe)));
    let id = resources.add(Resource::Child(child));

    let id_or_null = |id: Option<u64>| id.map_or(Value::Null, |id| Value::Number(id as f64));

    Ok(Value::Object(vec![
        ("pid".into(), pid),
        ("child".into(), Value::Number(id as f64)),
        ("stdin".into(), id_or_null(stdin)),
        ("stdout".into(), id_or_null(stdout)),
        ("stderr".into(), id_or_null(stderr)),
    ]))
}

/// `{ code, signal }` of an exit: the code, or the name of the signal that ended it.
pub fn exit_value(status: std::process::ExitStatus) -> Value {
    let code = status
        .code()
        .map_or(Value::Null, |code| Value::Number(f64::from(code)));

    Value::Object(vec![
        ("code".into(), code),
        ("signal".into(), signal_of(status)),
    ])
}

#[cfg(unix)]
fn signal_of(status: std::process::ExitStatus) -> Value {
    use std::os::unix::process::ExitStatusExt;

    status.signal().map_or(Value::Null, |signal| {
        Value::String(signal_name(signal).to_string())
    })
}

#[cfg(not(unix))]
fn signal_of(_status: std::process::ExitStatus) -> Value {
    Value::Null
}

const SIGNALS: [(i32, &str); 8] = [
    (1, "SIGHUP"),
    (2, "SIGINT"),
    (3, "SIGQUIT"),
    (6, "SIGABRT"),
    (9, "SIGKILL"),
    (13, "SIGPIPE"),
    (14, "SIGALRM"),
    (15, "SIGTERM"),
];

fn signal_name(number: i32) -> &'static str {
    SIGNALS
        .iter()
        .find(|(each, _)| *each == number)
        .map_or("SIGUNKNOWN", |(_, name)| name)
}

pub fn signal_number(name: &str) -> Result<i32, OpError> {
    SIGNALS
        .iter()
        .find(|(_, each)| *each == name)
        .map(|(number, _)| *number)
        .ok_or_else(|| {
            OpError::new(
                "EINVAL",
                format!("EINVAL: {name} is not a signal nerv knows"),
            )
        })
}

/// Runs the program to its end on this thread: `{ code, signal, stdout, stderr }`, with the
/// piped output as bytes. `input` goes to its stdin.
pub fn run_sync(spawn: &Spawn, input: Option<Vec<u8>>) -> Result<Value, OpError> {
    let mut command = command(spawn);

    if input.is_some() {
        command.stdin(Stdio::piped());
    }

    let mut child = command
        .spawn()
        .map_err(|error| spawn_error(error, &spawn.program))?;

    // Written from its own thread, so a child that writes much before it reads cannot stall
    // against us.
    let writer = input.and_then(|input| {
        let mut stdin = child.stdin.take()?;

        Some(std::thread::spawn(move || {
            use std::io::Write;

            // A child that exits without reading closes the pipe; that is its business.
            let _ = stdin.write_all(&input);
        }))
    });

    let output = child
        .wait_with_output()
        .map_err(|error| spawn_error(error, &spawn.program))?;

    if let Some(writer) = writer {
        let _ = writer.join();
    }

    let Value::Object(mut fields) = exit_value(output.status) else {
        unreachable!("an exit is an object");
    };

    fields.push(("stdout".into(), Value::Bytes(output.stdout)));
    fields.push(("stderr".into(), Value::Bytes(output.stderr)));

    Ok(Value::Object(fields))
}

/// The arguments of a spawn as they come from JS: the program, its arguments as strings,
/// and `{ cwd, env, stdin, stdout, stderr }`, each part optional.
pub fn parse(program: String, args: Value, options: Value) -> Result<Spawn, OpError> {
    let invalid = |what: &str| OpError::new("EINVAL", format!("EINVAL: {what}"));

    let Value::Array(items) = args else {
        return Err(invalid(
            "the arguments of a program are an array of strings",
        ));
    };

    let args = items
        .into_iter()
        .map(|item| match item {
            Value::String(text) => Ok(text),
            _ => Err(invalid("the arguments of a program are strings")),
        })
        .collect::<Result<Vec<_>, _>>()?;

    let mut spawn = Spawn {
        program,
        args,
        cwd: None,
        env: None,
        stdin: Pipe::Ignore,
        stdout: Pipe::Piped,
        stderr: Pipe::Inherit,
    };

    let Value::Object(fields) = options else {
        return Ok(spawn);
    };

    for (name, value) in fields {
        match (name.as_str(), value) {
            (_, Value::Undefined | Value::Null) => {}
            ("cwd", Value::String(cwd)) => spawn.cwd = Some(cwd),
            ("env", Value::Object(pairs)) => {
                let env = pairs
                    .into_iter()
                    .filter_map(|(name, value)| match value {
                        Value::String(value) => Some((name, value)),
                        _ => None,
                    })
                    .collect();

                spawn.env = Some(env);
            }
            ("stdin", Value::String(pipe)) => spawn.stdin = Pipe::parse(&pipe)?,
            ("stdout", Value::String(pipe)) => spawn.stdout = Pipe::parse(&pipe)?,
            ("stderr", Value::String(pipe)) => spawn.stderr = Pipe::parse(&pipe)?,
            (other, _) => {
                return Err(invalid(&format!(
                    "{other} is not a spawn option nerv knows, or its value is wrong"
                )));
            }
        }
    }

    Ok(spawn)
}
