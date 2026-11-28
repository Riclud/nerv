use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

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

/// Runs a script that reaches into `nerv:internal/*`, which only nerv's own tests may.
fn run_with_internals(name: &str) -> Output {
    Command::new(env!("CARGO_BIN_EXE_nerv"))
        .args(["run", script(name).to_str().unwrap()])
        .env("NERV_EXPOSE_INTERNALS", "1")
        .output()
        .expect("nerv starts")
}

/// Runs a script with a fresh directory as its working directory, so it can use relative
/// paths and leave nothing behind. `prepare` sets up what the script finds there.
fn run_in_temp_dir(name: &str, prepare: impl FnOnce(&Path)) -> Output {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}-{}", std::process::id()));

    std::fs::create_dir_all(&dir).expect("the temp directory is made");
    prepare(&dir);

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
         values true null undefined [ 1, 'two' ] { three: 3 }\n"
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
fn an_uncaught_error_shows_its_own_properties() {
    let output = run("error-props.js");
    let stderr = text(&output.stderr);

    assert_eq!(output.status.code(), Some(1));
    assert!(stderr.starts_with("Error: with a code\n"), "{stderr}");
    assert!(stderr.ends_with("{\n  code: 'E_CODE'\n}\n"), "{stderr}");
}

#[test]
fn a_thrown_value_that_is_not_an_error_is_marked_uncaught() {
    let output = run("throw-value.js");

    assert_eq!(output.status.code(), Some(1));
    assert_eq!(text(&output.stderr), "Uncaught { code: 42 }\n");
}

#[test]
fn a_missing_file_is_reported() {
    let output = nerv(&["run", "missing.js"]);

    assert_eq!(output.status.code(), Some(1));
    assert!(text(&output.stderr).starts_with("cannot read missing.js:"));
}

#[test]
fn wrong_arguments_print_usage() {
    for args in [&[][..], &["run"], &["start", "x.js"]] {
        let output = nerv(args);

        assert_eq!(output.status.code(), Some(2));
        assert_eq!(
            text(&output.stderr),
            "usage: nerv run <file> [args...]\n       nerv <file> [args...]\n       nerv test [path...]\n"
        );
    }
}

#[test]
fn typescript_modules_import_each_other_by_relative_path() {
    let output = run("modules/main.ts");

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert_eq!(text(&output.stdout), "hello, nerv 42 { x: 0, y: 0 }\n");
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
fn bare_imports_find_packages_in_node_modules() {
    let dir =
        Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("packages-{}", std::process::id()));
    let files = [
        (
            "main.js",
            r#"import plain from "plain"
import { add } from "@scope/tools"
import { twice } from "@scope/tools/math/twice"
import viaModule from "both-fields"
import bare from "no-manifest"
import typed from "typed"

console.log(plain, add(1, 2), twice(4), viaModule, bare, typed)

const failure = async (specifier) => {
  try {
    await import(specifier)
  } catch (error) {
    return error.message.split(": ").slice(1).join(": ")
  }
}

console.log(await failure("@scope/tools/hidden"))
console.log(await failure("missing-package"))
console.log(await failure("node:http"))
console.log(await failure("escapes"))
"#,
        ),
        (
            "node_modules/plain/package.json",
            r#"{ "name": "plain", "main": "lib/main.js" }"#,
        ),
        (
            "node_modules/plain/lib/main.js",
            "import { word } from \"dep\"\nimport { a } from \"./words\"\nimport { b } from \"./parts\"\n\
             export default `plain+${word}${a}${b}`\n",
        ),
        (
            "node_modules/plain/lib/words.js",
            "export const a = \"+a\"\n",
        ),
        (
            "node_modules/plain/lib/parts/index.ts",
            "export const b: string = \"+b\"\n",
        ),
        ("node_modules/dep/index.js", "export const word = \"dep\"\n"),
        (
            "node_modules/@scope/tools/package.json",
            r#"{
  "exports": {
    ".": { "require": "./cjs.cjs", "node": "./node.js", "import": "./esm/index.js" },
    "./math/*": "./esm/math/*.js"
  }
}"#,
        ),
        (
            "node_modules/@scope/tools/esm/index.js",
            "export const add = (a, b) => a + b\n",
        ),
        (
            "node_modules/@scope/tools/esm/math/twice.js",
            "export const twice = (n) => n * 2\n",
        ),
        (
            "node_modules/both-fields/package.json",
            r#"{ "module": "esm.js", "main": "cjs.js" }"#,
        ),
        (
            "node_modules/both-fields/esm.js",
            "export default \"module field\"\n",
        ),
        (
            "node_modules/no-manifest/index.js",
            "export default \"index.js\"\n",
        ),
        (
            "node_modules/typed/package.json",
            r#"{ "exports": "./src/index.ts" }"#,
        ),
        (
            "node_modules/typed/src/index.ts",
            "const name: string = \"typescript\"\n\nexport default name\n",
        ),
        (
            "node_modules/escapes/package.json",
            r#"{ "main": "../dep/index.js" }"#,
        ),
    ];

    for (path, content) in files {
        let path = dir.join(path);

        std::fs::create_dir_all(path.parent().unwrap()).expect("the directory is made");
        std::fs::write(path, content).expect("the file is written");
    }

    let output = nerv(&["run", dir.join("main.js").to_str().unwrap()]);
    let real_dir = std::fs::canonicalize(&dir).expect("the directory is there");

    std::fs::remove_dir_all(&dir).expect("the temp directory is removed");

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert_eq!(
        text(&output.stdout),
        "plain+dep+a+b 3 8 module field index.js typescript\n\
         './hidden' is not exported by package '@scope/tools' (see its package.json)\n\
         cannot find package 'missing-package' in node_modules above DIR\n\
         Node's module 'node:http' is not here yet; nerv has its own: nerv:fs, nerv:process, \
         nerv:hash\n\
         package 'escapes' points outside itself: ../dep/index.js\n"
            .replace("DIR", &real_dir.to_string_lossy())
    );
}

#[test]
fn scripts_cannot_import_the_internal_modules() {
    let output = run("unknown-op.js");

    assert_eq!(output.status.code(), Some(1));
    assert!(
        text(&output.stderr)
            .contains("'nerv:internal/ops' is internal to nerv; use the public nerv:* modules"),
        "{}",
        text(&output.stderr)
    );
}

/// Writes `files` under a fresh directory and runs its `main.js`.
fn run_tree(name: &str, files: &[(&str, &str)]) -> (Output, PathBuf) {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}-{}", std::process::id()));

    for (path, content) in files {
        let path = dir.join(path);

        std::fs::create_dir_all(path.parent().unwrap()).expect("the directory is made");
        std::fs::write(path, content).expect("the file is written");
    }

    let output = nerv(&["run", dir.join("main.js").to_str().unwrap()]);
    let real_dir = std::fs::canonicalize(&dir).expect("the directory is there");

    std::fs::remove_dir_all(&dir).expect("the temp directory is removed");

    (output, real_dir)
}

#[test]
fn a_big_script_is_compiled_once_and_runs_the_same_from_the_cache() {
    let dir =
        Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("bytecode-{}", std::process::id()));
    let cache = dir.join("cache");
    let mut big = String::from("exports.answer = function answer(n) { return n * 2 }\n");

    for index in 0..4000 {
        big.push_str(&format!(
            "exports.f{index} = (x) => x + {index} // padding past the 64 KiB mark\n"
        ));
    }

    big.push_str("exports.fail = () => { throw new Error(\"from line 4002\") }\n");

    let main = r#"import big from "big"

console.log(big.answer(21), String(big.answer), big.f3999(1))

try {
  big.fail()
} catch (error) {
  console.log(error.stack.split("\n")[1].trim().replace(/^.*node_modules/, "…"))
}
"#;

    for (path, content) in [
        ("main.js", main),
        ("node_modules/big/index.js", big.as_str()),
    ] {
        let path = dir.join(path);

        std::fs::create_dir_all(path.parent().unwrap()).expect("the directory is made");
        std::fs::write(path, content).expect("the file is written");
    }

    let run = |extra: &[(&str, &str)]| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_nerv"));

        command
            .args(["run", dir.join("main.js").to_str().unwrap()])
            .env("XDG_CACHE_HOME", &cache);

        for (name, value) in extra {
            command.env(name, value);
        }

        command.output().expect("nerv starts")
    };

    let kept = || std::fs::read_dir(cache.join("nerv/bytecode")).map_or(0, |dir| dir.count());
    let first = run(&[]);
    let after_first = kept();
    let second = run(&[]);
    let uncached = run(&[("NERV_NO_CACHE", "1")]);
    let after_all = kept();

    std::fs::remove_dir_all(&dir).expect("the temp directory is removed");

    let expected = "42 function answer(n) { return n * 2 } 4000\n…/big/index.js:4002:34)\n";

    assert_eq!(first.status.code(), Some(0), "{}", text(&first.stderr));
    assert_eq!(text(&first.stdout), expected);
    assert_eq!(text(&second.stdout), expected);
    assert_eq!(text(&uncached.stdout), expected);
    assert_eq!((after_first, after_all), (1, 1));
}

#[test]
fn commonjs_packages_are_required_and_imported() {
    let main = r#"import counter, { count, label } from "counter"
import dual from "dual"
import names from "reexports"
import { inner, outer } from "reexports"
import data from "./data.json"

console.log(count(), count(), label, counter.dir.endsWith("node_modules/counter"))
console.log(dual, names.outer, inner, outer, data.list)
console.log(typeof process, process.platform === "linux", process.argv.length, process.env.HOME !== undefined)

const { failures } = await import("failing")

for (const failure of failures) console.log(failure)

try {
  await import("throws")
} catch (error) {
  console.log(error.message, error.stack.split("\n")[1].trim().replace(/^.*node_modules/, "…"))
}
"#;
    let files = [
        ("main.js", main),
        ("data.json", r#"{ "list": [1, 2] }"#),
        (
            "node_modules/counter/index.js",
            "const { start } = require(\"./lib/start\")\nconst config = require(\"./config.json\")\n\
             let n = start\n\
             exports.count = () => ++n\nexports.label = config.label\nexports.dir = __dirname\n\
             module.exports.same = require(\"./lib/start\") === require(\"./lib/start.js\")\n",
        ),
        ("node_modules/counter/lib/start.js", "exports.start = 10\n"),
        (
            "node_modules/counter/config.json",
            r#"{ "label": "from json" }"#,
        ),
        (
            "node_modules/dual/package.json",
            r#"{ "exports": { ".": { "import": "./esm.mjs", "require": "./cjs.cjs" } } }"#,
        ),
        ("node_modules/dual/esm.mjs", "export default \"esm side\"\n"),
        (
            "node_modules/dual/cjs.cjs",
            "module.exports = \"cjs side\"\n",
        ),
        (
            "node_modules/reexports/index.js",
            "\"use strict\";\nvar __exportStar = (m, e) => Object.assign(e, m);\n\
             __exportStar(require(\"./inner\"), exports);\nmodule.exports.outer = \"outer\"\n",
        ),
        (
            "node_modules/reexports/inner.js",
            "Object.defineProperty(exports, \"inner\", { enumerable: true, get: () => \"inner\" })\n",
        ),
        (
            "node_modules/failing/index.js",
            "const attempt = (f) => { try { f(); return \"no error\" } catch (e) { return [e.code, e.message.replace(/ from .*: /, \": \")].join(\" \") } }\n\
             exports.failures = [\n\
               attempt(() => require(\"http\")),\n\
               attempt(() => require(\"node:cluster\")),\n\
               attempt(() => require(\"./tla.mjs\")),\n\
               attempt(() => require(\"./missing\")),\n\
               attempt(() => require(\"nerv:fs\")),\n\
               require.resolve(\"./esm.mjs\").endsWith(\"failing/esm.mjs\"),\n\
               require(\"./cycle-a\").seen,\n\
               require(\"path\").join(\"a\", \"b\") + require(\"node:path\").sep,\n\
               typeof require(\"events\") + typeof require(\"nerv:hash\").sha256,\n\
               require(\"./esm.mjs\").x,\n\
             ]\n",
        ),
        ("node_modules/failing/esm.mjs", "export const x = 1\n"),
        (
            "node_modules/failing/tla.mjs",
            "await null\nexport const y = 2\n",
        ),
        (
            "node_modules/failing/cycle-a.js",
            "exports.early = \"early\"\nexports.seen = require(\"./cycle-b\").saw\n",
        ),
        (
            "node_modules/failing/cycle-b.js",
            "exports.saw = require(\"./cycle-a\").early\n",
        ),
        (
            "node_modules/throws/index.js",
            "// one\n// two\nthrow new Error(\"thrown on line 3\")\n",
        ),
    ];

    let (output, dir) = run_tree("commonjs", &files);
    let failing = dir.join("node_modules/failing");
    let failing = failing.display();

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert_eq!(
        text(&output.stdout),
        format!(
            "11 12 from json true\n\
             esm side outer inner outer [ 1, 2 ]\n\
             object true 2 true\n\
             MODULE_NOT_FOUND cannot require 'http': Node's module 'http' is not here yet\n\
             MODULE_NOT_FOUND cannot require 'node:cluster': Node's module 'cluster' is not here yet\n\
             ERR_REQUIRE_ASYNC_MODULE {failing}/tla.mjs uses top-level await, so it cannot be loaded at once\n\
             MODULE_NOT_FOUND cannot require './missing': cannot find module {failing}/missing\n\
             no error\n\
             true\n\
             early\n\
             a/b/\n\
             functionfunction\n\
             1\n\
             thrown on line 3 …/throws/index.js:3:11)\n"
        )
    );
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
    let output = run_with_internals("unknown-op.js");

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert_eq!(
        text(&output.stdout),
        "ENOSYS there is no op called no.such.op\n"
    );
}

#[test]
fn an_unknown_sync_op_throws_enosys() {
    let output = run_with_internals("unknown-sync-op.js");

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert_eq!(
        text(&output.stdout),
        "ENOSYS there is no op called no.such.op\n"
    );
}

#[test]
fn process_gives_arguments_environment_and_exit() {
    let dir = std::fs::canonicalize(env!("CARGO_TARGET_TMPDIR")).expect("the directory exists");
    let output = Command::new(env!("CARGO_BIN_EXE_nerv"))
        .args([
            "run",
            script("process.js").to_str().unwrap(),
            "7",
            "two words",
        ])
        .env("NERV_TEST_VALUE", "set")
        .env_remove("NERV_TEST_MISSING")
        .current_dir(&dir)
        .output()
        .expect("nerv starts");

    assert_eq!(output.status.code(), Some(7), "{}", text(&output.stderr));
    assert_eq!(
        text(&output.stdout),
        format!(
            "[ '7', 'two words' ]\ntrue true\nset string undefined\n{}\nEINVAL\nexiting\n",
            dir.display()
        )
    );
}

#[test]
fn exit_stops_the_script_where_no_catch_or_finally_sees_it() {
    let output = run("exit-uncatchable.js");

    assert_eq!(output.status.code(), Some(255), "{}", text(&output.stderr));
    assert_eq!(text(&output.stdout), "before the exit\n");
    assert_eq!(text(&output.stderr), "");
}

#[test]
fn sha256_matches_known_digests_and_sha256sum() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("hash-{}", std::process::id()));

    std::fs::create_dir_all(&dir).expect("the temp directory is made");

    // Not a multiple of the 1 MiB chunk, and not repeating inside a chunk.
    let big: Vec<u8> = (0..3 * 1024 * 1024 + 12_345_u32)
        .map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8)
        .collect();
    let big_path = dir.join("big.bin");
    let empty_path = dir.join("empty.bin");

    std::fs::write(&big_path, &big).expect("the big file is written");
    std::fs::write(&empty_path, b"").expect("the empty file is written");

    let expected = Command::new("sha256sum")
        .arg(&big_path)
        .output()
        .expect("sha256sum runs");
    let expected = text(&expected.stdout);
    let expected = expected.split_whitespace().next().expect("a digest");

    let output = Command::new(env!("CARGO_BIN_EXE_nerv"))
        .arg("run")
        .arg(script("hash.js"))
        .args([&big_path, &empty_path, &dir.join("missing"), &dir])
        .output()
        .expect("nerv starts");

    std::fs::remove_dir_all(&dir).expect("the temp directory is removed");

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert_eq!(
        text(&output.stdout),
        format!(
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855\n\
             ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad\n\
             e58f1e8c55fa105bdd3f40e5037eb0b039b5998d52c05e6cd98878dd2da5cab2\n\
             ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad\n\
             true\n{expected}\n\
             e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855\n\
             ENOENT\nEISDIR\nEINVAL\nTypeError\nenough\nAbortError\n\
             e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855\n"
        )
    );
}

// console.expected is what Node 26 prints for the same script; the one deliberate
// difference is the first line of an error's stack, which the script fakes on both sides.
#[test]
fn console_formats_values_like_node() {
    let output = run("console.js");
    let expected =
        std::fs::read_to_string(script("console.expected")).expect("the expected output");

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert_eq!(text(&output.stdout), expected);
}

#[test]
fn node_s_path_util_events_and_os_print_what_node_prints() {
    let output = run("node-modules.js");
    let expected =
        std::fs::read_to_string(script("node-modules.expected")).expect("the expected output");

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert_eq!(text(&output.stdout), expected);
}

#[test]
fn buffer_prints_what_node_prints() {
    let output = run("node-buffer.js");
    let expected =
        std::fs::read_to_string(script("node-buffer.expected")).expect("the expected output");

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert_eq!(text(&output.stdout), expected);
}

#[test]
fn node_fs_prints_what_node_prints() {
    let output = run_in_temp_dir("node-fs.js", |_| {});
    let expected =
        std::fs::read_to_string(script("node-fs.expected")).expect("the expected output");

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert_eq!(text(&output.stdout), expected);
}

#[test]
fn node_fs_reads_by_position_and_in_ranges_as_node_does() {
    let output = run_in_temp_dir("node-fs-ranges.js", |_| {});
    let expected =
        std::fs::read_to_string(script("node-fs-ranges.expected")).expect("the expected output");

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert_eq!(text(&output.stdout), expected);
}

#[test]
fn bun_file_slice_reads_only_its_range_as_bun_does() {
    let output = run_in_temp_dir("bun-file-slice.js", |_| {});
    let expected =
        std::fs::read_to_string(script("bun-file-slice.expected")).expect("the expected output");

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert_eq!(text(&output.stdout), expected);
}

#[test]
fn a_file_handle_reads_from_a_position() {
    let output = run_in_temp_dir("fs-ranges.js", |_| {});

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert_eq!(
        text(&output.stdout),
        r#"["012","789",null,null,null]
["2345678"]
4567 2 0
345
"#
    );
}

#[test]
fn fs_watch_reports_what_changes_and_ends_with_close() {
    let output = run_in_temp_dir("fs-watch.js", |_| {});
    let expected =
        std::fs::read_to_string(script("fs-watch.expected")).expect("the expected output");

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert_eq!(text(&output.stdout), expected);
}

#[test]
fn stdout_and_stderr_take_text_as_it_is() {
    let output = run("write.js");

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert_eq!(
        text(&output.stdout),
        "aé\nline\ncboolean boolean 1 2\n|callback\n"
    );
    assert_eq!(text(&output.stderr), "err more\n");
}

#[test]
fn crypto_prints_what_node_prints() {
    let output = run("node-crypto.js");
    let expected =
        std::fs::read_to_string(script("node-crypto.expected")).expect("the expected output");

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert_eq!(text(&output.stdout), expected);
}

#[test]
fn urls_parse_and_change_as_in_node() {
    let output = run("url.js");
    let expected = std::fs::read_to_string(script("url.expected")).expect("the expected output");

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert_eq!(text(&output.stdout), expected);
}

#[test]
fn the_smaller_globals_behave_as_in_node() {
    let output = run("globals.js");
    let expected =
        std::fs::read_to_string(script("globals.expected")).expect("the expected output");

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert_eq!(text(&output.stdout), expected);
}

#[test]
fn a_server_answers_fetch_and_stops() {
    let output = run("http-serve.js");
    let stderr = text(&output.stderr);

    assert_eq!(output.status.code(), Some(0), "{stderr}");
    assert_eq!(
        text(&output.stdout),
        r#"["127.0.0.1",true,true]
[200,"text/plain;charset=UTF-8","plain GET /"]
{"method":"POST","body":"the body","q":["1","2"],"mine":"yes","type":"text/plain;charset=UTF-8"}
["PUT",true,false]
{"method":"PUT","body":"hi","q":[],"mine":"from a Request","type":null}
"3145728"
["streamed","chunked","one two three"]
[200,true,"plain GET /plain"]
[404,false,"no such page"]
[[500,"Internal Server Error"],[500,"Internal Server Error"]]
[["slow","slow","slow"],true]
["fetch failed","ECONNREFUSED"]
[503,"handled: always"]
"both stopped"
"#
    );
    assert!(stderr.contains("Error: the handler broke"), "{stderr}");
    assert!(
        stderr.contains("TypeError: the fetch handler must give a Response"),
        "{stderr}"
    );
}

#[test]
fn sqlite_answers_in_bun_s_shape() {
    let output = run_in_temp_dir("sqlite.js", |_| {});

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert_eq!(
        text(&output.stdout),
        r#"true
{"changes":1,"lastInsertRowid":1}
{"changes":1,"lastInsertRowid":2}
{"changes":1,"lastInsertRowid":3}
{"changes":1,"lastInsertRowid":4}
true
[{"id":1,"name":"a.txt","size":10,"score":1.5},{"id":2,"name":"b.txt","size":20,"score":null},{"id":3,"name":"c.txt","size":30,"score":null},{"id":4,"name":"d.txt","size":1,"score":null}]
[["b.txt"],["c.txt"]]
{"id":1,"name":"a.txt","size":10,"score":1.5,"data":{"0":1,"1":2}}
null
{"n":4,"total":61}
["id","name"]
["a.txt","b.txt"]
[true,[1,2]]
{"big":9007199254740991,"real":1.25,"text":"é","empty":null}
["SQLiteError","SQLITE_CONSTRAINT",true]
["SQLiteError","SQLITE_ERROR",true]
["SQLiteError","ERR_SQLITE_PARAMS",true]
["TypeError",null,false]
[2,false]
["Error",null,false]
true
["kept","t1","t2"]
{"v":"world"}
["SQLiteError","SQLITE_READONLY",true]
["SQLiteError","ERR_SQLITE_CLOSED",true]
["SQLiteError","SQLITE_CANTOPEN",true]
["SQLiteError","SQLITE_CANTOPEN",true]
"#
    );
}

#[test]
fn parse_args_reads_a_command_line_as_node_does() {
    let output = run("parse-args.js");
    let expected =
        std::fs::read_to_string(script("parse-args.expected")).expect("the expected output");

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert_eq!(text(&output.stdout), expected);
}

#[test]
fn programs_are_started_piped_waited_and_killed() {
    let output = run("spawn.js");

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert_eq!(
        text(&output.stdout),
        r#"["number","hello from echo\n",0,0]
["line one\nline two\n",0]
[null,"oops\n",3,3]
[143,null,"SIGTERM",true]
"/\n"
"set-\n"
"ENOENT"
[2,null,"fed in","err\n"]
0
"#
    );
}

#[test]
fn collation_follows_the_locale_as_in_node() {
    // The default locale is the system's, so the test sets it; the expected output was
    // printed by Node 26 under the same LANG.
    let output = Command::new(env!("CARGO_BIN_EXE_nerv"))
        .args(["run", script("intl.js").to_str().unwrap()])
        .env("LANG", "ru_RU.UTF-8")
        .env_remove("LC_ALL")
        .env_remove("LC_COLLATE")
        .output()
        .expect("nerv starts");
    let expected = std::fs::read_to_string(script("intl.expected")).expect("the expected output");

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert_eq!(text(&output.stdout), expected);
}

#[test]
fn blob_and_file_behave_as_in_node() {
    let output = run("blob.js");
    let expected = std::fs::read_to_string(script("blob.expected")).expect("the expected output");

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert_eq!(text(&output.stdout), expected);
}

#[test]
fn the_bun_global_does_what_bun_does() {
    let output = run_in_temp_dir("bun-global.js", |_| {});
    let expected =
        std::fs::read_to_string(script("bun-global.expected")).expect("the expected output");

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert_eq!(text(&output.stdout), expected);
}

#[test]
fn workers_run_apart_and_talk_by_messages() {
    let output = run("worker.js");

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert_eq!(
        text(&output.stdout),
        r#"{"ready":true,"self":true}
{"doubled":42,"upper":"HI","sum":6}
[2,4,6]
["error",true]
[8999994,true]
true
true
"done"
"#
    );
}

#[test]
fn terminate_stops_a_worker_in_a_loop_that_never_yields() {
    let output = run_in_temp_dir("worker-terminate.js", |_| {});

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert_eq!(text(&output.stdout), "\"spinning\"\n[true,true]\n");
}

#[test]
fn assert_module_tty_process_and_v8_print_what_node_prints() {
    let output = run("node-more.js");
    let expected =
        std::fs::read_to_string(script("node-more.expected")).expect("the expected output");

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert_eq!(text(&output.stdout), expected);
}

#[test]
fn writable_and_transform_streams_behave_as_in_node() {
    let output = run("web-streams.js");
    let expected =
        std::fs::read_to_string(script("web-streams.expected")).expect("the expected output");

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert_eq!(text(&output.stdout), expected);
}

#[test]
fn forms_and_clones_behave_as_in_node() {
    let output = run("formdata.js");
    let expected =
        std::fs::read_to_string(script("formdata.expected")).expect("the expected output");

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert_eq!(text(&output.stdout), expected);
}

#[test]
fn standard_input_is_read_in_pieces() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_nerv"))
        .args(["run", script("stdin.js").to_str().unwrap()])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("nerv starts");

    let mut input = String::from("héllo wörld ");

    input.push_str(&"x".repeat(200_000));
    input.push_str("end");

    let mut stdin = child.stdin.take().expect("stdin is piped");

    // Written from its own thread, so nerv's output cannot fill up while we still write.
    let writer = std::thread::spawn(move || stdin.write_all(input.as_bytes()));
    let output = child.wait_with_output().expect("nerv ends");

    writer.join().unwrap().expect("the input is written");

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert_eq!(text(&output.stdout), "200017 \"héllo wörld \" true\n");
}

#[test]
fn a_file_given_without_run_is_run() {
    let output = nerv(&[script("hello.js").to_str().unwrap()]);
    let with_run = run("hello.js");

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert_eq!(output.stdout, with_run.stdout);
    assert_eq!(nerv(&["no-such-file.js"]).status.code(), Some(2));
}

#[test]
fn bytes_written_to_stdout_and_stderr_stay_as_they_are() {
    let output = run("stdout-bytes.js");

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert_eq!(output.stdout, b"\x01\xff\x00\ntext\n\xc8\xc9");
    assert_eq!(output.stderr, b"\xfe\n");
}

#[test]
fn standard_input_flows_as_node_s_events() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_nerv"))
        .args(["run", script("stdin-events.js").to_str().unwrap()])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("nerv starts");

    let mut stdin = child.stdin.take().expect("stdin is piped");

    let writer = std::thread::spawn(move || stdin.write_all(&vec![7u8; 300_000]));
    let output = child.wait_with_output().expect("nerv ends");

    writer.join().unwrap().expect("the input is written");

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert_eq!(text(&output.stdout), "300000 true\n");
}

#[test]
fn a_text_import_gives_the_file_as_a_string() {
    let output = run("import-text.js");
    let expected =
        std::fs::read_to_string(script("import-text.expected")).expect("the expected output");

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert_eq!(text(&output.stdout), expected);
}

#[test]
fn a_bun_import_gives_the_members_of_the_global() {
    let output = run("bun-module.js");
    let expected =
        std::fs::read_to_string(script("bun-module.expected")).expect("the expected output");

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert_eq!(text(&output.stdout), expected);
}

#[test]
fn node_fs_copies_links_and_globs_as_node_does() {
    let output = run("node-fs-cp.js");
    let expected =
        std::fs::read_to_string(script("node-fs-cp.expected")).expect("the expected output");

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert_eq!(text(&output.stdout), expected);
}

#[test]
fn node_os_tells_what_the_machine_is() {
    let output = run("node-os-info.js");
    let expected =
        std::fs::read_to_string(script("node-os-info.expected")).expect("the expected output");

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert_eq!(text(&output.stdout), expected);
}

#[test]
fn bun_which_and_the_stdio_array_do_what_bun_does() {
    let output = run("bun-which-stdio.js");
    let expected =
        std::fs::read_to_string(script("bun-which-stdio.expected")).expect("the expected output");

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert_eq!(text(&output.stdout), expected);
}

#[test]
fn process_on_signal_hears_signals_and_does_not_keep_the_program_alive() {
    let output = run("node-signals.js");
    let expected =
        std::fs::read_to_string(script("node-signals.expected")).expect("the expected output");

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert_eq!(text(&output.stdout), expected);
}

#[test]
fn a_program_killed_right_before_exit_is_gone() {
    let output = run("bun-kill.js");

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));

    let pid: u32 = text(&output.stdout)
        .trim()
        .parse()
        .expect("the pid is printed");
    let state = format!("/proc/{pid}/stat");

    // Gone, or a zombie that nobody has collected yet.
    for _ in 0..40 {
        let ended = std::fs::read_to_string(&state).map_or(true, |stat| {
            stat.rsplit(") ")
                .next()
                .is_some_and(|rest| rest.starts_with('Z'))
        });

        if ended {
            return;
        }

        std::thread::sleep(std::time::Duration::from_millis(50));
    }

    panic!("the program {pid} is still running");
}

#[test]
fn readline_gives_the_lines_of_standard_input_as_node_does() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_nerv"))
        .args(["run", script("readline.js").to_str().unwrap()])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("nerv starts");

    let mut stdin = child.stdin.take().expect("stdin is piped");

    stdin
        .write_all(b"a\r\nbb\n\nlast")
        .expect("the input is written");
    drop(stdin);

    let output = child.wait_with_output().expect("nerv ends");
    let expected =
        std::fs::read_to_string(script("readline.expected")).expect("the expected output");

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert_eq!(text(&output.stdout), expected);
}

#[test]
fn child_process_and_process_events_print_what_node_prints() {
    let output = run("node-child-process.js");
    let expected = std::fs::read_to_string(script("node-child-process.expected"))
        .expect("the expected output");

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert_eq!(text(&output.stdout), expected);
}

#[test]
fn a_body_over_the_limit_is_refused_even_when_its_size_is_not_said() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_nerv"))
        .args(["run", script("http-limit.js").to_str().unwrap()])
        .stdout(std::process::Stdio::piped())
        .spawn()
        .expect("nerv starts");

    let mut stdout = std::io::BufReader::new(child.stdout.take().expect("stdout is piped"));
    let mut port = String::new();

    std::io::BufRead::read_line(&mut stdout, &mut port).expect("the port is printed");

    let ask = |request: &str| {
        let mut stream =
            TcpStream::connect(("127.0.0.1", port.trim().parse::<u16>().unwrap())).unwrap();
        let mut reply = String::new();

        stream.write_all(request.as_bytes()).unwrap();
        stream.read_to_string(&mut reply).unwrap();

        reply
    };

    let small = ask(
        "POST / HTTP/1.1\r\nHost: h\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n5\r\nhello\r\n0\r\n\r\n",
    );
    let big = ask(
        "POST / HTTP/1.1\r\nHost: h\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n14\r\n01234567890123456789\r\n0\r\n\r\n",
    );
    let declared = ask(
        "POST / HTTP/1.1\r\nHost: h\r\nContent-Length: 20\r\nConnection: close\r\n\r\n01234567890123456789",
    );

    let _ = child.kill();
    let _ = child.wait();

    assert!(
        small.starts_with("HTTP/1.1 200") && small.ends_with("read 5 from IPv4"),
        "{small}"
    );
    assert!(
        big.starts_with("HTTP/1.1 413") && big.ends_with("refused: E2BIG"),
        "{big}"
    );
    assert!(declared.starts_with("HTTP/1.1 413"), "{declared}");
}

#[test]
fn a_streamed_body_goes_out_as_it_is_written_and_a_proxy_passes_it_on() {
    let output = run("http-upload.js");

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert_eq!(
        text(&output.stdout),
        r#"{"method":"POST","first":"first ","firstBeforeEnd":true,"header":null}
{"method":"PUT","first":"via ","firstBeforeEnd":true,"header":"proxy"}
["first second","via proxy"]
["TypeError","the source broke"]
"#
    );
}

#[test]
fn request_signal_aborts_when_the_client_goes_away() {
    let output = run("http-gone.js");

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert_eq!(
        text(&output.stdout),
        "\"false\"\n\"AbortError\"\n[\"AbortError\",\"The client went away\"]\n"
    );
}

#[test]
fn an_unref_timer_fires_but_does_not_keep_the_program_alive() {
    let output = run_with_internals("timer-unref.js");

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert_eq!(
        text(&output.stdout),
        "unref'd, before the end\nticks 2\nkept\n"
    );
}

// abort.expected is what Node 26 prints for the same script.
#[test]
fn abort_signals_and_events_behave_like_node() {
    let output = run("abort.js");
    let expected = std::fs::read_to_string(script("abort.expected")).expect("the expected output");

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert_eq!(text(&output.stdout), expected);
}

#[test]
fn a_listener_that_throws_reaches_the_uncaught_handler_after_the_others_ran() {
    let output = run("listener-throws.js");

    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        text(&output.stdout),
        "the next listener still runs\ndispatched true\n"
    );
    assert!(text(&output.stderr).contains("Error: listener failed"));
}

#[test]
fn performance_counts_milliseconds_from_the_start() {
    let output = run("performance.js");

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert_eq!(
        text(&output.stdout),
        "number true true\ntrue true\ntrue\ntrue\ntrue true\n[object Performance]\n"
    );
}

#[test]
fn modules_know_their_url_and_whether_they_are_main() {
    let output = run("meta.js");

    assert_eq!(
        text(&output.stdout),
        "true true true\ntrue true meta.js true true\n"
    );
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
    let output = run_in_temp_dir("fs-files.js", |_| {});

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

#[cfg(unix)]
#[test]
fn directories_and_metadata_work_and_fail_with_node_codes() {
    use std::os::unix::fs::{PermissionsExt, symlink};

    // The superuser reads a locked file anyway, so the test would prove nothing.
    let user = Command::new("id").arg("-u").output().expect("id runs");

    if text(&user.stdout).trim() == "0" {
        return;
    }

    let output = run_in_temp_dir("fs-tree.js", |dir| {
        symlink("target.txt", dir.join("link")).expect("the link is made");
        std::fs::write(dir.join("locked.txt"), "secret").expect("the file is made");
        std::fs::set_permissions(
            dir.join("locked.txt"),
            std::fs::Permissions::from_mode(0o000),
        )
        .expect("the file is locked");
    });

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert_eq!(
        text(&output.stdout),
        r#"[{"name":"er","isFile":false,"isDirectory":true,"isSymlink":false}]
["EEXIST","ENOENT","ENOTDIR","EEXIST"]
[{"name":"a.txt","isFile":true,"isDirectory":false,"isSymlink":false},{"name":"b.txt","isFile":true,"isDirectory":false,"isSymlink":false},{"name":"sub","isFile":false,"isDirectory":true,"isSymlink":false}]
[{"name":"link","isFile":false,"isDirectory":false,"isSymlink":true},{"name":"locked.txt","isFile":true,"isDirectory":false,"isSymlink":false},{"name":"plain.txt","isFile":true,"isDirectory":false,"isSymlink":false},{"name":"target.txt","isFile":true,"isDirectory":false,"isSymlink":false},{"name":"tree","isFile":false,"isDirectory":true,"isSymlink":false}]
["ENOENT","ENOTDIR"]
["size","isFile","isDirectory","isSymlink","mtimeMs","atimeMs","birthtimeMs","mode"]
[12,true,false,false]
[true,true,"number",true]
true
[true,false,false,true,12]
["ENOENT","ENOENT"]
[1500000000000,1600000000000.5]
["ENOENT","EINVAL"]
[true,true,false,false]
true
a
["ENOENT","EINVAL"]
[false,"a"]
["ENOENT","EISDIR"]
"EACCES"
"EACCES"
[true,true,false]
true
"ENOENT"
"ENOTEMPTY"
false
[false,true]
false
"ENOENT"
"#
    );
}

/// One request as the test server sees it.
struct Request {
    method: String,
    path: String,
    headers: Vec<(String, String)>,
    body: String,
}

fn read_request(stream: &mut TcpStream) -> Request {
    let mut data = Vec::new();
    let mut chunk = [0; 1024];

    let head_end = loop {
        let read = stream.read(&mut chunk).expect("the request arrives");

        data.extend_from_slice(&chunk[..read]);

        if let Some(at) = data.windows(4).position(|window| window == b"\r\n\r\n") {
            break at + 4;
        }

        assert!(read > 0, "the client hung up before the request ended");
    };

    let head = String::from_utf8_lossy(&data[..head_end]).into_owned();
    let mut lines = head.lines();
    let mut start = lines.next().expect("a request line").split(' ');
    let method = start.next().expect("a method").to_string();
    let path = start.next().expect("a path").to_string();
    let headers: Vec<(String, String)> = lines
        .filter_map(|line| line.split_once(':'))
        .map(|(name, value)| (name.to_ascii_lowercase(), value.trim().to_string()))
        .collect();
    let length: usize = headers
        .iter()
        .find(|(name, _)| name == "content-length")
        .map_or(0, |(_, value)| value.parse().expect("a length"));

    while data.len() < head_end + length {
        let read = stream.read(&mut chunk).expect("the body arrives");

        data.extend_from_slice(&chunk[..read]);
    }

    Request {
        method,
        path,
        headers,
        body: String::from_utf8_lossy(&data[head_end..head_end + length]).into_owned(),
    }
}

fn respond(stream: &mut TcpStream, status: &str, headers: &[&str], body: &[u8]) {
    let mut head = format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\n", body.len());

    for header in headers {
        head.push_str(header);
        head.push_str("\r\n");
    }

    head.push_str("Connection: close\r\n\r\n");
    stream.write_all(head.as_bytes()).expect("the head is sent");
    stream.write_all(body).expect("the body is sent");
}

/// Holds `/drip` back until `/go` opens it; once open it stays open.
#[derive(Default)]
struct Gate {
    open: Mutex<bool>,
    opened: Condvar,
}

impl Gate {
    fn open(&self) {
        *self.open.lock().unwrap() = true;
        self.opened.notify_all();
    }

    fn wait(&self) {
        let open = self.open.lock().unwrap();
        let _open = self.opened.wait_while(open, |open| !*open).unwrap();
    }
}

fn answer(mut stream: TcpStream, gate: &Gate) {
    let request = read_request(&mut stream);
    let header = |name: &str| {
        request
            .headers
            .iter()
            .find(|(key, _)| key == name)
            .map_or("-", |(_, value)| value.as_str())
            .to_string()
    };

    match request.path.as_str() {
        "/text" => respond(
            &mut stream,
            "200 OK",
            &[
                "Content-Type: text/plain; charset=utf-8",
                "X-Thing: a thing",
            ],
            b"hello from the server",
        ),
        "/json" => respond(
            &mut stream,
            "200 OK",
            &["Content-Type: application/json"],
            br#"{"ok":true,"list":[1,"two",null],"nested":{"x":1.5}}"#,
        ),
        "/redirect" => respond(&mut stream, "302 Found", &["Location: /text"], b""),
        "/echo" => {
            let echoed = format!("{}|{}|{}", request.method, request.body, header("x-test"));

            respond(&mut stream, "200 OK", &[], echoed.as_bytes());
        }
        "/bytes" => respond(&mut stream, "200 OK", &[], &(0..=255).collect::<Vec<u8>>()),
        "/bad-utf8" => respond(&mut stream, "200 OK", &[], b"a\xffb"),
        "/drip" => {
            let head = "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n";

            // A client that gave up has closed the connection; that is not an error here.
            let _ = stream.write_all(format!("{head}5\r\nfirst\r\n").as_bytes());
            gate.wait();
            let _ = stream.write_all(b"7\r\n second\r\n0\r\n\r\n");
        }
        "/go" => {
            gate.open();
            respond(&mut stream, "200 OK", &[], b"go");
        }
        _ => respond(&mut stream, "404 Not Found", &[], b"nothing here"),
    }
}

/// Answers on a free local port, one thread per connection, for as long as the test runs.
fn serve() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port is free");
    let port = listener.local_addr().expect("an address").port();

    let gate = Arc::new(Gate::default());

    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let gate = gate.clone();

            std::thread::spawn(move || answer(stream, &gate));
        }
    });

    port
}

/// What the server of the abort test saw.
#[derive(Default)]
struct Watch {
    asked: Mutex<Vec<String>>,
    /// Connections of unanswered requests that the client closed.
    hung: AtomicUsize,
}

/// A server whose `/hang` never answers: it waits for the client to give up and counts
/// that. `/hung` answers with the count so far, and everything else with "ok".
fn serve_and_watch() -> (u16, Arc<Watch>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port is free");
    let port = listener.local_addr().expect("an address").port();
    let watch = Arc::new(Watch::default());
    let shared = watch.clone();

    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let watch = shared.clone();

            std::thread::spawn(move || {
                let request = read_request(&mut stream);

                watch.asked.lock().unwrap().push(request.path.clone());

                match request.path.as_str() {
                    "/hung" => {
                        let count = watch.hung.load(Ordering::SeqCst).to_string();

                        respond(&mut stream, "200 OK", &[], count.as_bytes());
                    }
                    "/hang" => {
                        let mut rest = [0; 16];

                        // The read ends with 0 bytes or an error once the client has closed.
                        while stream.read(&mut rest).is_ok_and(|read| read > 0) {}

                        watch.hung.fetch_add(1, Ordering::SeqCst);
                    }
                    _ => respond(&mut stream, "200 OK", &[], b"ok"),
                }
            });
        }
    });

    (port, watch)
}

/// A port that was free a moment ago and has nobody listening.
fn dead_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port is free");

    listener.local_addr().expect("an address").port()
}

#[test]
fn fetch_talks_to_a_local_server() {
    let port = serve();
    let dead = dead_port();
    let output = run_in_temp_dir("fetch-local.js", |dir| {
        std::fs::write(dir.join("port"), port.to_string()).expect("the port is written");
        std::fs::write(dir.join("dead-port"), dead.to_string()).expect("the port is written");
    });

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert_eq!(
        text(&output.stdout),
        r#"["function","function","function",false]
[200,"OK",true,true]
["text/plain; charset=utf-8",true,"a thing"]
[null,["connection","content-length","content-type","x-thing"],4]
connection: close
content-length: 21
content-type: text/plain; charset=utf-8
x-thing: a thing
false
hello from the server
true
["text",true,"the body of this response was already read"]
["json",true,"the body of this response was already read"]
["bytes",true,"the body of this response was already read"]
["arrayBuffer",true,"the body of this response was already read"]
{"ok":true,"list":[1,"two",null],"nested":{"x":1.5}}
[200,true,"hello from the server"]
[404,"Not Found",false,"nothing here"]
POST|ping é|object
PUT|hi|pairs
PATCH||headers
[true,256,0,255]
true
true
[true,"fetch failed","ECONNREFUSED"]
true
"EINVAL"
"EINVAL"
"a GET request cannot have a body"
"a body must be a string, a Uint8Array, a ReadableStream or null"
["a, b","spaced",[["content-type","a, b"],["x-other","spaced"]]]
[[["x-other","set"]],false]
[["a","1"]]
"TypeError"
[201,true,"Made","","text/plain;charset=UTF-8"]
["made here",false,2]
"RangeError"
"#
    );
}

#[test]
fn fetch_stops_the_request_when_its_signal_aborts() {
    let (port, watch) = serve_and_watch();
    let started = Instant::now();
    let output = run_in_temp_dir("fetch-abort.js", |dir| {
        std::fs::write(dir.join("port"), port.to_string()).expect("the port is written");
    });

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert_eq!(
        text(&output.stdout),
        r#"["AbortError","This operation was aborted",true]
true
true
["AbortError","This operation was aborted",true]
true
["TimeoutError","The operation was aborted due to timeout",true]
"any"
"4"
[200,["AbortError","This operation was aborted",true]]
"ok"
1
"the signal must be an AbortSignal"
"ok"
"ok"
true
"#
    );
    // Nothing waited for the requests that were never going to be answered.
    assert!(started.elapsed() < Duration::from_secs(4));

    let mut asked = watch.asked.lock().unwrap().clone();

    asked.sort();

    assert_eq!(
        asked,
        [
            "/hang", "/hang", "/hang", "/hang", "/hung", "/ok", "/ok", "/ok", "/ok", "/ok"
        ]
    );
}

#[test]
fn a_response_body_is_read_in_pieces_as_they_arrive() {
    let port = serve();
    let output = run_in_temp_dir("fetch-stream.js", |dir| {
        std::fs::write(dir.join("port"), port.to_string()).expect("the port is written");
    });

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert_eq!(
        text(&output.stdout),
        r#""first"
"AbortError"
["first",true,true]
"go"
" second"
"hello from the server"
["the body of this response was already read",false]
[true,"TypeError"]
[256,0,256]
"built"
null
["hi!",true]
"a body must be a string, a Uint8Array, an ArrayBuffer, a Blob, a FormData, URLSearchParams, a ReadableStream or null"
"#
    );
}

#[test]
fn streams_pull_queue_cancel_and_fail_like_the_standard() {
    let output = run("streams.js");

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert_eq!(
        text(&output.stdout),
        r#"[["start","pull 1","pull 2"],false]
[{"value":1,"done":false},true]
[{"value":2,"done":false},{"value":3,"done":false},{"done":true},["start","pull 1","pull 2","pull 3"]]
"closed"
"the stream is locked to a reader"
{"value":"a","done":false}
["the reader was released","the reader was released",false]
"b"
{"done":true}
[["no reason"],false,{"value":2,"done":false}]
undefined
["no reason","why"]
1
[{"value":"late","done":false},1]
["TypeError",0]
["source broke","source broke"]
"source broke"
"start threw"
6
"RangeError"
"RangeError"
["[object ReadableStream]","RangeError","TypeError","TypeError"]
"a locked stream cannot be cancelled"
"#
    );
}

#[test]
fn files_are_opened_and_read_and_written_in_pieces() {
    let output = run_in_temp_dir("fs-handles.js", |_| {});

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert_eq!(
        text(&output.stdout),
        r#""one two"
["one ","two",null]
"EBADF"
"one two three"
"ENOENT"
"EEXIST"
"TypeError"
"EINVAL"
[65536,34464]
[100000,true]
65536
"EBADF"
"files are opened with open() or create()"
"#
    );
}

#[test]
fn a_cancelled_op_is_forgotten_and_the_loop_still_ends() {
    let output = run_with_internals("op-cancel.js");

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert_eq!(
        text(&output.stdout),
        "\"pending\"\ntrue\ntrue\n1\n\"pending\"\ntrue\n[true,false]\n\"function\"\n"
    );
}

#[test]
fn text_is_encoded_and_decoded_as_utf8() {
    let output = run("text.js");

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert_eq!(
        text(&output.stdout),
        "Uint8Array 18\nпривет, nerv\nA\n2\nA\u{fffd}B\n12 \n\
         TypeError the data is not valid UTF-8\nRangeError\n\
         [\"é✓😀\u{feff}\"] \"\u{fffd}\"\n"
    );
}

#[test]
fn fetch_is_a_lazy_global_shared_with_its_module() {
    let output = run("lazy-globals.js");

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert_eq!(
        text(&output.stdout),
        "function function true\nfalse\nreplaced\n"
    );
}

#[cfg(unix)]
#[test]
fn hash_tree_lists_digests_sorted_and_skips_symlinks() {
    let dir =
        Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("hash-tree-{}", std::process::id()));
    let files = [
        ("b.txt", "bee"),
        ("a/z.txt", "zed"),
        ("a/y y.txt", "why"),
        ("a/c/d", ""),
    ];

    for (path, content) in files {
        std::fs::create_dir_all(dir.join(path).parent().unwrap()).expect("directories are made");
        std::fs::write(dir.join(path), content).expect("the file is written");
    }

    std::fs::create_dir_all(dir.join("empty")).expect("an empty directory is made");
    std::os::unix::fs::symlink(dir.join("a"), dir.join("link-to-dir")).expect("a link is made");
    std::os::unix::fs::symlink(dir.join("b.txt"), dir.join("link-to-file"))
        .expect("a link is made");

    let output = Command::new(env!("CARGO_BIN_EXE_nerv"))
        .arg("run")
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/hash-tree/nerv.ts"))
        .arg(&dir)
        .output()
        .expect("nerv starts");

    let mut expected = String::new();

    for path in ["a/c/d", "a/y y.txt", "a/z.txt", "b.txt"] {
        let sum = Command::new("sha256sum")
            .arg(dir.join(path))
            .output()
            .expect("sha256sum runs");
        let sum = text(&sum.stdout);

        expected += &format!(
            "{}  {path}\n",
            sum.split_whitespace().next().expect("a digest")
        );
    }

    std::fs::remove_dir_all(&dir).expect("the temp directory is removed");

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert_eq!(text(&output.stdout), expected);
    assert!(
        text(&output.stderr).starts_with("4 files, 9 bytes, "),
        "{}",
        text(&output.stderr)
    );
}

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// `nerv test` from the workspace root, with the times (`12ms`, `(34 ms)`) blanked out.
fn nerv_test(args: &[&str]) -> (Option<i32>, String, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_nerv"))
        .arg("test")
        .args(args)
        .current_dir(workspace_root())
        .output()
        .expect("nerv starts");

    (
        output.status.code(),
        without_times(&text(&output.stdout)),
        text(&output.stderr),
    )
}

fn without_times(output: &str) -> String {
    let lines: Vec<String> = output.lines().map(blank_time).collect();

    lines.join("\n") + "\n"
}

/// `(12ms)` or `(12 ms)` at the end of a line becomes `(Tms)` or `(T ms)`.
fn blank_time(line: &str) -> String {
    let Some(open) = line.rfind('(') else {
        return line.to_string();
    };

    let inner = &line[open + 1..];
    let unit = inner.trim_start_matches(|ch: char| ch.is_ascii_digit());

    if unit.len() == inner.len() || !(unit == "ms)" || unit == " ms)") {
        return line.to_string();
    }

    format!("{}(T{unit}", &line[..open])
}

#[test]
fn the_runner_s_own_tests_pass() {
    let (code, stdout, stderr) = nerv_test(&["tests/nerv"]);

    assert_eq!(code, Some(0), "{stdout}{stderr}");
    assert!(stdout.contains("tests/nerv/matchers.test.ts\n"), "{stdout}");
    assert!(stdout.contains("0 failed, 0 skipped (T ms)\n"), "{stdout}");
    assert!(!stdout.contains('✗'), "{stdout}");
}

#[test]
fn failing_and_skipped_tests_are_reported_and_fail_the_run() {
    let (code, stdout, _) = nerv_test(&["tests/nerv/fixtures/mixed.ts"]);

    assert_eq!(code, Some(1));
    assert!(
        stdout.starts_with(
            "tests/nerv/fixtures/mixed.ts\n  \
             ✓ passes (Tms)\n  \
             ✗ fails on toBe\n    \
             AssertionError: expect(received).toBe(2)\n\n    \
             Expected: 2\n    \
             Received: 1\n        \
             at <anonymous> ("
        ),
        "{stdout}"
    );
    assert!(
        stdout.contains("(tests/nerv/fixtures/mixed.ts:")
            || stdout.contains("fixtures/mixed.ts:8:13)")
    );
    assert!(stdout.contains("\n  - is skipped (skipped)\n"), "{stdout}");
    assert!(
        stdout.contains("\n  ✓ passes after a wait (Tms)\n"),
        "{stdout}"
    );
    assert!(stdout.contains("\n    Error: boom\n"), "{stdout}");
    assert!(
        stdout.contains("Expected: { a: [ 1, { b: 3 } ] }\n    Received: { a: [ 1, { b: 2 } ] }"),
        "{stdout}"
    );
    // Tests after a failure still run, and what they print comes before their line.
    assert!(
        stdout.contains("\nprinted by a test\n  ✓ runs after the failures (Tms)\n"),
        "{stdout}"
    );
    assert!(
        stdout.ends_with("\n3 passed, 3 failed, 1 skipped (T ms)\n"),
        "{stdout}"
    );
}

#[test]
fn only_runs_the_marked_tests_of_its_file() {
    let (code, stdout, _) = nerv_test(&["tests/nerv/fixtures/only.ts"]);

    assert_eq!(code, Some(0));
    assert_eq!(
        stdout,
        "tests/nerv/fixtures/only.ts\n  \
         - not selected (skipped)\n  \
         ✓ selected one (Tms)\n  \
         ✓ selected two (Tms)\n\n\
         2 passed, 0 failed, 1 skipped (T ms)\n"
    );
}

#[test]
fn a_test_still_pending_when_the_loop_runs_dry_fails() {
    let (code, stdout, _) = nerv_test(&["tests/nerv/fixtures/pending.ts"]);

    assert_eq!(code, Some(1));
    assert_eq!(
        stdout,
        "tests/nerv/fixtures/pending.ts\n  \
         ✓ passes first (Tms)\n  \
         ✗ never finishes\n    \
         a promise is awaited that can never settle: nothing is left to wait for\n\n\
         1 passed, 1 failed, 0 skipped (T ms)\n"
    );
}

#[test]
fn an_unhandled_rejection_fails_the_test_that_caused_it() {
    let (code, stdout, _) = nerv_test(&["tests/nerv/fixtures/unhandled.ts"]);

    assert_eq!(code, Some(1));
    assert!(
        stdout.contains(
            "  ✗ leaves a rejection behind\n    Uncaught (in promise) Error: nobody catches this\n"
        ),
        "{stdout}"
    );
    assert!(
        stdout.ends_with("0 passed, 1 failed, 0 skipped (T ms)\n"),
        "{stdout}"
    );
}

#[test]
fn exit_and_uncaught_errors_fail_one_test_and_the_file_goes_on() {
    let (code, stdout, _) = nerv_test(&["tests/nerv/fixtures/survives.ts"]);

    assert_eq!(code, Some(1));
    assert!(
        stdout.starts_with(
            "tests/nerv/fixtures/survives.ts\n  \
             ✗ calls exit\n    \
             Error: exit(3) was called in a test\n"
        ),
        "{stdout}"
    );
    assert!(
        stdout.contains("\n  ✗ throws in a timer\n    Uncaught Error: thrown later\n"),
        "{stdout}"
    );
    assert!(
        stdout.contains(
            "\n  ✗ leaves two rejections behind\n    Uncaught (in promise) Error: first\n"
        ),
        "{stdout}"
    );
    assert!(
        stdout
            .ends_with("  ✓ still runs after them (Tms)\n\n1 passed, 3 failed, 0 skipped (T ms)\n"),
        "{stdout}"
    );
}

#[test]
fn a_file_that_throws_while_loading_fails_the_run() {
    let (code, stdout, _) = nerv_test(&["tests/nerv/fixtures/load-error.ts"]);

    assert_eq!(code, Some(1));
    assert!(
        stdout.contains("  ✗ the file failed to run\n    Error: broken before any test\n"),
        "{stdout}"
    );
    assert!(
        stdout.ends_with("0 passed, 1 failed, 0 skipped (T ms)\n"),
        "{stdout}"
    );
}

#[test]
fn tests_are_found_in_the_current_directory_by_name() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("find-{}", std::process::id()));
    let passing = "import { test } from \"nerv:test\"\ntest(\"ok\", () => {})\n";
    let failing = "throw new Error(\"must not run\")\n";

    for (path, content) in [
        ("b.test.js", passing),
        ("sub/a.test.ts", passing),
        ("sub/helper.ts", failing),
        ("sub/deeper/c.test.js", passing),
        ("notes.test.txt", failing),
        ("node_modules/x.test.js", failing),
        ("target/y.test.js", failing),
        (".git/z.test.js", failing),
    ] {
        std::fs::create_dir_all(dir.join(path).parent().unwrap()).expect("directories are made");
        std::fs::write(dir.join(path), content).expect("the file is written");
    }

    let output = Command::new(env!("CARGO_BIN_EXE_nerv"))
        .arg("test")
        .current_dir(&dir)
        .output()
        .expect("nerv starts");

    let empty = dir.join("empty");

    std::fs::create_dir_all(&empty).expect("an empty directory is made");

    let nothing = Command::new(env!("CARGO_BIN_EXE_nerv"))
        .arg("test")
        .current_dir(&empty)
        .output()
        .expect("nerv starts");

    std::fs::remove_dir_all(&dir).expect("the temp directory is removed");

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stdout));
    assert_eq!(
        without_times(&text(&output.stdout)),
        "b.test.js\n  ✓ ok (Tms)\n\
         sub/a.test.ts\n  ✓ ok (Tms)\n\
         sub/deeper/c.test.js\n  ✓ ok (Tms)\n\n\
         3 passed, 0 failed, 0 skipped (T ms)\n"
    );
    assert_eq!(nothing.status.code(), Some(1));
    assert_eq!(text(&nothing.stderr), "no test files found\n");
}

#[test]
fn a_closed_pipe_does_not_crash_the_runner() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_nerv"))
        .args(["test", "tests/nerv"])
        .current_dir(workspace_root())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("nerv starts");

    // Like `| head -1`: read one line, then close the pipe while the runner still writes.
    let mut stdout = child.stdout.take().expect("stdout is piped");
    let mut first = [0; 1];

    stdout.read_exact(&mut first).expect("the runner prints");
    drop(stdout);

    let output = child.wait_with_output().expect("nerv ends");

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert!(!text(&output.stderr).contains("panicked"));
}
