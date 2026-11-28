use std::process::ExitCode;

const USAGE: &str = "usage: nerv run <file>";

fn main() -> ExitCode {
    eprintln!("{USAGE}");

    ExitCode::from(2)
}
