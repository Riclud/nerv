//! `nerv test`: finds the test files and runs each one in a fresh engine and event loop, so
//! a test file cannot see what another one did.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::rc::Rc;
use std::time::Instant;

use nerv_runtime::{Host, TestProgress};

/// `println!` that takes a closed pipe (`nerv test | head`) as fine, like the script output.
macro_rules! say {
    ($($arg:tt)*) => {{
        let _ = writeln!(std::io::stdout().lock(), $($arg)*);
    }};
}

const SKIPPED_DIRS: [&str; 3] = ["node_modules", "target", ".git"];

pub fn run(paths: &[String]) -> ExitCode {
    // Tests run in UTC unless TZ says otherwise, as under bun test, so a date in a test
    // reads the same on every machine.
    if std::env::var_os("TZ").is_none() {
        // SAFETY: nothing else runs yet; no thread has been started that reads the
        // environment.
        unsafe { std::env::set_var("TZ", "UTC") };
    }

    let roots: Vec<PathBuf> = match paths {
        [] => vec![PathBuf::from(".")],
        _ => paths.iter().map(PathBuf::from).collect(),
    };

    let started = Instant::now();
    let mut files = Vec::new();

    for root in &roots {
        if let Err(error) = find(root, &mut files) {
            eprintln!("cannot read {}: {error}", root.display());

            return ExitCode::FAILURE;
        }
    }

    if files.is_empty() {
        eprintln!("no test files found");

        return ExitCode::FAILURE;
    }

    let mut total = TestProgress::default();

    for file in &files {
        say!("{}", display(file));

        let progress = run_file(file);

        total.passed += progress.passed;
        total.failed += progress.failed;
        total.skipped += progress.skipped;
    }

    say!(
        "\n{} passed, {} failed, {} skipped ({} ms)",
        total.passed,
        total.failed,
        total.skipped,
        started.elapsed().as_millis()
    );

    if total.failed > 0 {
        return ExitCode::FAILURE;
    }

    ExitCode::SUCCESS
}

/// Adds the test files under `root` (or `root` itself, when it is a file) in path order.
fn find(root: &Path, files: &mut Vec<PathBuf>) -> std::io::Result<()> {
    if !std::fs::metadata(root)?.is_dir() {
        files.push(root.to_path_buf());

        return Ok(());
    }

    let mut entries = Vec::new();

    for entry in std::fs::read_dir(root)? {
        entries.push(entry?);
    }

    entries.sort_by_key(|entry| entry.file_name());

    for entry in entries {
        let name = entry.file_name().to_string_lossy().into_owned();
        let kind = entry.file_type()?;

        // Links are not followed, so a loop cannot trap the walk.
        if kind.is_dir() && !SKIPPED_DIRS.contains(&name.as_str()) {
            find(&entry.path(), files)?;
        }

        if kind.is_file() && is_test_file(&name) {
            files.push(entry.path());
        }
    }

    Ok(())
}

fn is_test_file(name: &str) -> bool {
    name.ends_with(".test.js") || name.ends_with(".test.ts")
}

fn display(file: &Path) -> String {
    file.strip_prefix(".").unwrap_or(file).display().to_string()
}

/// Runs one file and prints what went wrong outside the tests themselves.
fn run_file(file: &Path) -> TestProgress {
    let host = match Host::for_tests(file) {
        Ok(host) => Rc::new(host),
        Err(error) => return failed_to_run(&error),
    };

    let (mut engine, event_loop) = match crate::start(&host) {
        Ok(started) => started,
        Err(error) => return failed_to_run(&error),
    };

    let result = nerv_runtime::run_test_file(&mut engine, &event_loop, &host);

    // The program ended under a test (a loop with nothing left to wait for): that test is
    // the one that failed.
    let Err(error) = result else {
        return host.test_progress();
    };

    if let Some(name) = host.fail_running_test() {
        say!("  ✗ {name}");
        print_indented(&error);

        return host.test_progress();
    }

    let mut progress = host.test_progress();

    progress.failed += 1;
    say!("  ✗ the file failed to run");
    print_indented(&error);

    progress
}

fn failed_to_run(error: &dyn std::fmt::Display) -> TestProgress {
    say!("  ✗ the file failed to run");
    print_indented(error);

    TestProgress {
        failed: 1,
        ..TestProgress::default()
    }
}

fn print_indented(error: &dyn std::fmt::Display) {
    // Frames inside nerv itself (the runner) tell the reader nothing.
    for line in error
        .to_string()
        .lines()
        .filter(|line| !line.contains("(nerv:"))
    {
        say!("    {line}");
    }
}
