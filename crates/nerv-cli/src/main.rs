use std::io::Write;
use std::path::Path;
use std::process::ExitCode;
use std::rc::Rc;

use engine_quickjs::QuickJs;
use nerv_engine::{Output, Stream};
use nerv_runtime::FileModules;

const USAGE: &str = "usage: nerv run <file>";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();

    let [command, file] = args.as_slice() else {
        return usage();
    };

    if command != "run" {
        return usage();
    }

    run(Path::new(file))
}

fn run(file: &Path) -> ExitCode {
    let mut engine = match QuickJs::new(terminal(), Rc::new(FileModules::new())) {
        Ok(engine) => engine,
        Err(error) => return fail(&error),
    };

    match nerv_runtime::run_file(&mut engine, file) {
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
