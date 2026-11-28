use std::path::{Path, PathBuf};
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

/// Runs a script with an empty directory as its working directory, so it can use relative
/// paths and leave nothing behind.
fn run_in_temp_dir(name: &str) -> Output {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}-{}", std::process::id()));

    std::fs::create_dir_all(&dir).expect("the temp directory is made");

    let output = Command::new(env!("CARGO_BIN_EXE_nerv"))
        .args(["run", script(name).to_str().unwrap()])
        .current_dir(&dir)
        .output()
        .expect("nerv starts");

    std::fs::remove_dir_all(&dir).expect("the temp directory is removed");

    output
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

#[test]
fn typescript_modules_import_each_other_by_relative_path() {
    let output = run("modules/main.ts");

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert_eq!(text(&output.stdout), "hello, nerv 42 {\"x\":0,\"y\":0}\n");
}

#[test]
fn a_typescript_stack_points_at_the_typescript_source() {
    let output = run("ts-error.ts");
    let stderr = text(&output.stderr);

    assert_eq!(output.status.code(), Some(1));
    assert!(stderr.starts_with("Error: no user given\n"), "{stderr}");
    assert!(stderr.contains("at nameOf ("), "{stderr}");
    assert!(stderr.contains("ts-error.ts:6:24)"), "{stderr}");
    assert!(stderr.contains("ts-error.ts:12:"), "{stderr}");
}

#[test]
fn a_typescript_syntax_error_shows_the_place() {
    let output = run("ts-syntax.ts");
    let stderr = text(&output.stderr);

    assert_eq!(output.status.code(), Some(1));
    assert!(stderr.contains("ts-syntax.ts:"), "{stderr}");
    assert!(
        stderr.contains("Expected `,` or `)` but found `=>`"),
        "{stderr}"
    );
}

#[test]
fn a_missing_import_names_the_file() {
    let output = run("missing-import.js");
    let stderr = text(&output.stderr);

    assert_eq!(output.status.code(), Some(1));
    assert!(stderr.contains("cannot find module /"), "{stderr}");
    assert!(stderr.contains("/tests/js/does-not-exist.js"), "{stderr}");
}

#[test]
fn bare_imports_are_refused_for_now() {
    let output = run("bare-import.js");
    let stderr = text(&output.stderr);

    assert_eq!(output.status.code(), Some(1));
    assert!(stderr.contains("not 'left-pad'"), "{stderr}");
}

#[test]
fn timers_and_microtasks_run_in_node_order() {
    let output = run("timers.js");

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert_eq!(
        text(&output.stdout),
        "sync\nmicrotask\nqueueMicrotask\ntimeout 0\ninterval 1\ninterval 2\ninterval 3\n\
         args x y\ntimeout 80\nnested\n"
    );
}

#[test]
fn top_level_await_waits_for_a_timer() {
    let output = run("await.ts");

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert_eq!(text(&output.stdout), "waited at least 30 ms: true\n");
}

#[test]
fn an_unhandled_rejection_ends_the_program() {
    let output = run("unhandled.js");
    let stderr = text(&output.stderr);

    assert_eq!(output.status.code(), Some(1));
    assert_eq!(text(&output.stdout), "start\n");
    assert!(
        stderr.starts_with("Uncaught (in promise) Error: nobody catches this\n"),
        "{stderr}"
    );
}

#[test]
fn a_rejection_handled_in_the_same_turn_is_fine() {
    let output = run("handled-late.js");

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert_eq!(text(&output.stdout), "caught: caught in the same turn\n");
}

#[test]
fn an_error_in_a_timer_ends_the_program() {
    let output = run("timer-throws.js");
    let stderr = text(&output.stderr);

    assert_eq!(output.status.code(), Some(1));
    assert_eq!(text(&output.stdout), "");
    assert!(stderr.starts_with("RangeError: from a timer\n"), "{stderr}");
}

#[test]
fn a_top_level_await_that_never_settles_is_reported() {
    let output = run("never-settles.js");

    assert_eq!(output.status.code(), Some(1));
    assert!(text(&output.stderr).contains("nothing is left to wait for"));
}

#[test]
fn files_are_read_through_the_loop() {
    let output = run("read-text.ts");

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert_eq!(
        text(&output.stdout),
        "first file | второй файл\nmissing: ENOENT\n"
    );
}

#[test]
fn an_unknown_op_rejects_with_enosys() {
    let output = run("unknown-op.js");

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert_eq!(
        text(&output.stdout),
        "ENOSYS there is no op called no.such.op\n"
    );
}

#[test]
fn modules_know_their_url_and_whether_they_are_main() {
    let output = run("meta.js");

    assert_eq!(text(&output.stdout), "true true true\n");
}

// A read from a pipe nobody writes to yet cannot finish; a timer must still run meanwhile.
#[cfg(unix)]
#[test]
fn a_waiting_read_does_not_block_timers() {
    let fifo = script("fs/fifo");
    let _ = std::fs::remove_file(&fifo);
    let made = Command::new("mkfifo")
        .arg(&fifo)
        .status()
        .expect("mkfifo runs");

    assert!(made.success());

    let writer_path = fifo.clone();
    let writer = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(300));
        std::fs::write(&writer_path, "late data\n").expect("the pipe takes the data");
    });

    let output = run("read-does-not-block.js");

    writer.join().expect("the writer finishes");
    std::fs::remove_file(&fifo).expect("the pipe is removed");

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert_eq!(
        text(&output.stdout),
        "timer ran while the read waited\nread: late data\n"
    );
}

#[test]
fn files_are_written_appended_and_read_as_text_and_bytes() {
    let output = run_in_temp_dir("fs-files.js");

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert_eq!(
        text(&output.stdout),
        "\"héllo, мир\\n\"\n\
         replaced\n\
         \"one\\ntwo\\n\"\n\
         true 256 true\n\
         0\n\
         [114,101,112]\n\
         path coerced\n\
         ENOENT: cannot read missing.txt: No such file or directory (os error 2)\n\
         ENOENT\nEISDIR\nENOENT\nENOENT\nENOTDIR\nEISDIR\nEILSEQ\nEINVAL\nEINVAL\nEINVAL\n"
    );
}
