use std::path::PathBuf;
use std::process::{Command, Output};

fn script(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/js")
        .join(name)
}

fn nerv(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_nerv"))
        .args(args)
        .output()
        .expect("nerv starts")
}

fn run(name: &str) -> Output {
    nerv(&["run", script(name).to_str().unwrap()])
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

#[test]
fn hello_prints_to_stdout_and_stderr() {
    let output = run("hello.js");

    assert_eq!(output.status.code(), Some(0));
    assert_eq!(
        text(&output.stdout),
        "hello from nerv\n\
         numbers 1 1.5 -0 NaN 9007199254740992\n\
         values true null undefined [1,\"two\"] {\"three\":3}\n"
    );
    assert_eq!(text(&output.stderr), "to stderr\n");
}

#[test]
fn an_uncaught_error_prints_its_stack_and_exits_with_1() {
    let output = run("error.js");
    let stderr = text(&output.stderr);

    assert_eq!(output.status.code(), Some(1));
    assert_eq!(text(&output.stdout), "before\n");
    assert!(
        stderr.starts_with("TypeError: something went wrong\n"),
        "{stderr}"
    );
    assert!(stderr.contains("at fail ("), "{stderr}");
    assert!(stderr.contains("error.js:2:13)"), "{stderr}");
    assert!(stderr.contains("error.js:6:1)"), "{stderr}");
}

#[test]
fn a_thrown_value_that_is_not_an_error_is_marked_uncaught() {
    let output = run("throw-value.js");

    assert_eq!(output.status.code(), Some(1));
    assert_eq!(text(&output.stderr), "Uncaught {\"code\":42}\n");
}

#[test]
fn a_missing_file_is_reported() {
    let output = nerv(&["run", "missing.js"]);

    assert_eq!(output.status.code(), Some(1));
    assert!(text(&output.stderr).starts_with("cannot read missing.js:"));
}

#[test]
fn wrong_arguments_print_usage() {
    let output = nerv(&[]);

    assert_eq!(output.status.code(), Some(2));
    assert_eq!(text(&output.stderr), "usage: nerv run <file>\n");
}
