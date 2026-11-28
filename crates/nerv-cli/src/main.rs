mod test;

use std::io::Write;
use std::path::Path;
use std::process::ExitCode;
use std::rc::Rc;

use engine_quickjs::{Embedding, QuickJs};
use nerv_engine::{Output, ScriptError, Stream};
use nerv_runtime::{EventLoop, FileModules, Host};

const USAGE: &str = "usage: nerv run <file> [args...]\n       nerv test [path...]";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();

    match args.as_slice() {
        [command, file, script_args @ ..] if command == "run" => {
            run(Path::new(file), script_args.to_vec())
        }
        [command, paths @ ..] if command == "test" => test::run(paths),
        _ => usage(),
    }
}

fn run(file: &Path, args: Vec<String>) -> ExitCode {
    let host = match Host::new(file, args) {
        Ok(host) => Rc::new(host),
        Err(error) => return fail(&error),
    };

    let (mut engine, event_loop) = match start(&host) {
        Ok(started) => started,
        Err(error) => return fail(&error),
    };

    match nerv_runtime::run_file(&mut engine, &event_loop, &host) {
        // The low 8 bits, as the system keeps them: exit(-1) is 255, as in Node.
        Ok(code) => ExitCode::from((code & 0xff) as u8),
        Err(error) => fail(&error),
    }
}

/// A fresh engine and event loop for `host`'s script.
fn start(host: &Rc<Host>) -> Result<(QuickJs, Rc<EventLoop>), ScriptError> {
    let event_loop = Rc::new(EventLoop::new());
    let engine = QuickJs::new(Embedding {
        output: terminal(),
        modules: Rc::new(modules()),
        scheduler: event_loop.clone(),
        sync_ops: host.clone(),
    })?;

    Ok((engine, event_loop))
}

/// `NERV_EXPOSE_INTERNALS=1` lets scripts import `nerv:internal/*`, for nerv's own tests.
fn modules() -> FileModules {
    if std::env::var_os("NERV_EXPOSE_INTERNALS").is_some_and(|value| value == "1") {
        return FileModules::exposing_internals();
    }

    FileModules::new()
}

/// Prints to stdout and stderr; a closed pipe (`nerv run x | head`) is not an error. Text
/// without a newline (a progress line) is flushed at once, as it would wait for one.
fn terminal() -> Output {
    Rc::new(|stream, text| {
        let _ = match stream {
            Stream::Out => print_to(&mut std::io::stdout().lock(), text),
            Stream::Err => print_to(&mut std::io::stderr().lock(), text),
        };
    })
}

fn print_to(out: &mut impl Write, text: &str) -> std::io::Result<()> {
    out.write_all(text.as_bytes())?;

    if text.ends_with('\n') {
        return Ok(());
    }

    out.flush()
}

fn fail(error: &dyn std::fmt::Display) -> ExitCode {
    eprintln!("{error}");

    ExitCode::FAILURE
}

fn usage() -> ExitCode {
    eprintln!("{USAGE}");

    ExitCode::from(2)
}
