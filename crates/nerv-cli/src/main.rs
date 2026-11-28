use std::io::Write;
use std::path::Path;
use std::process::ExitCode;
use std::rc::Rc;

use engine_quickjs::{Embedding, QuickJs};
use nerv_engine::{Output, Stream};
use nerv_runtime::{EventLoop, FileModules, Host};

const USAGE: &str = "usage: nerv run <file> [args...]";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();

    let [command, file, script_args @ ..] = args.as_slice() else {
        return usage();
    };

    if command != "run" {
        return usage();
    }

    run(Path::new(file), script_args.to_vec())
}

fn run(file: &Path, args: Vec<String>) -> ExitCode {
    let host = match Host::new(file, args) {
        Ok(host) => Rc::new(host),
        Err(error) => return fail(&error),
    };

    let event_loop = Rc::new(EventLoop::new());
    let embedding = Embedding {
        output: terminal(),
        modules: Rc::new(FileModules::new()),
        scheduler: event_loop.clone(),
        sync_ops: host.clone(),
    };

    let mut engine = match QuickJs::new(embedding) {
        Ok(engine) => engine,
        Err(error) => return fail(&error),
    };

    match nerv_runtime::run_file(&mut engine, &event_loop, &host) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => fail(&error),
    }
}

/// Prints to stdout and stderr; a closed pipe (`nerv run x | head`) is not an error.
fn terminal() -> Output {
    Rc::new(|stream, text| {
        let _ = match stream {
            Stream::Out => writeln!(std::io::stdout().lock(), "{text}"),
            Stream::Err => writeln!(std::io::stderr().lock(), "{text}"),
        };
    })
}

fn fail(error: &dyn std::fmt::Display) -> ExitCode {
    eprintln!("{error}");

    ExitCode::FAILURE
}

fn usage() -> ExitCode {
    eprintln!("{USAGE}");

    ExitCode::from(2)
}
