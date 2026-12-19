mod test;

use std::io::Write;
use std::path::Path;
use std::process::ExitCode;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use engine_quickjs::{Embedding, QuickJs};
use nerv_engine::{Output, ScriptError, Stream};
use nerv_runtime::{Envelope, EventLoop, FileModules, Host, Launcher, Link};

const USAGE: &str = "usage: nerv run <file> [args...]\n       nerv run <file> --compile-only [--out <dir>]\n       nerv <file> [args...]\n       nerv test [path...]";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();

    match args.as_slice() {
        [command, file, rest @ ..]
            if command == "run" && rest.iter().any(|arg| arg == "--compile-only") =>
        {
            compile_only(Path::new(file), rest)
        }
        [command, file, script_args @ ..] if command == "run" => {
            run(Path::new(file), script_args.to_vec())
        }
        [command, paths @ ..] if command == "test" => test::run(paths),
        // `nerv app.ts`, as Bun and Node take it, for tools that start a runtime so.
        [file, script_args @ ..] if Path::new(file).is_file() => {
            run(Path::new(file), script_args.to_vec())
        }
        _ => usage(),
    }
}

/// `nerv run <file> --compile-only [--out <dir>]`: writes the module's bytecode into `dir`
/// (`PULSAR_BYTECODE_DIR` when `--out` is missing), under the name the runtime reads it by,
/// and prints its path. Nothing of the script runs.
fn compile_only(file: &Path, args: &[String]) -> ExitCode {
    let Some(out) = out_dir(args) else {
        return usage();
    };

    // The runtime names a module by its canonical path, so the same path is compiled.
    let name = match std::fs::canonicalize(file) {
        Ok(path) => path.to_string_lossy().into_owned(),
        Err(error) => return fail(&format!("cannot read {}: {error}", file.display())),
    };

    let host = match Host::new(file, Vec::new()) {
        Ok(host) => Rc::new(host),
        Err(error) => return fail(&error),
    };

    let (mut engine, _event_loop) = match start(&host) {
        Ok(started) => started,
        Err(error) => return fail(&error),
    };

    let (code, bytecode) = match engine.compile_main(&name) {
        Ok(compiled) => compiled,
        Err(error) => return fail(&error),
    };

    let target = out.join(nerv_runtime::bytecode_file_name(
        &nerv_runtime::stable_name(&name),
        &code,
    ));

    if let Err(error) = write_atomically(&target, &bytecode) {
        return fail(&format!("cannot write {}: {error}", target.display()));
    }

    println!("{}", target.display());

    ExitCode::SUCCESS
}

fn out_dir(args: &[String]) -> Option<std::path::PathBuf> {
    let mut args = args.iter();

    while let Some(arg) = args.next() {
        if arg == "--out" {
            return args.next().map(std::path::PathBuf::from);
        }

        if let Some(dir) = arg.strip_prefix("--out=") {
            return Some(std::path::PathBuf::from(dir));
        }
    }

    std::env::var_os("PULSAR_BYTECODE_DIR").map(std::path::PathBuf::from)
}

fn write_atomically(file: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let partial = file.with_extension(format!("{}.part", std::process::id()));

    let written = file
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| std::fs::write(&partial, bytes))
        .and_then(|()| std::fs::rename(&partial, file));

    if written.is_err() {
        let _ = std::fs::remove_file(&partial);
    }

    written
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
    start_stoppable(host, None)
}

/// Like `start`, for a script that `stop` ends wherever it is: a worker.
fn start_stoppable(
    host: &Rc<Host>,
    stop: Option<Arc<AtomicBool>>,
) -> Result<(QuickJs, Rc<EventLoop>), ScriptError> {
    let event_loop = Rc::new(EventLoop::new());

    event_loop.set_launcher(launcher());
    let engine = QuickJs::new(Embedding {
        output: terminal(),
        modules: Rc::new(modules()),
        scheduler: event_loop.clone(),
        sync_ops: host.clone(),
        interrupt: stop.clone(),
    })?;

    if let Some(stop) = stop {
        event_loop.stop_when(stop);
    }

    host.attach(&event_loop);

    Ok((engine, event_loop))
}

/// Starts each worker on a thread of its own, with an engine and loop of its own.
fn launcher() -> Launcher {
    Arc::new(|path, link| {
        // A thread that cannot start drops the link, and the parent hears the worker ended.
        let _ = std::thread::Builder::new()
            .name("nerv-worker".into())
            .spawn(move || run_worker(&path, link));
    })
}

fn run_worker(path: &Path, link: Link) {
    let Link {
        inbox,
        outbox,
        stop,
    } = link;

    let host = match Host::for_worker(path, outbox.clone()) {
        Ok(host) => Rc::new(host),
        Err(error) => {
            let _ = outbox.send(Envelope::Error(error.to_string()));

            return;
        }
    };

    let (mut engine, event_loop) = match start_stoppable(&host, Some(stop.clone())) {
        Ok(started) => started,
        Err(error) => return host.report_failure(error.to_string()),
    };

    host.set_inbox(event_loop.adopt_inbox(inbox));

    let result = nerv_runtime::run_worker(&mut engine, &event_loop, &host);

    // A terminated worker's interruption is not news to anyone.
    if let Err(error) = result
        && !stop.load(Ordering::Relaxed)
    {
        host.report_failure(error.to_string());
    }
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
