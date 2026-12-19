//! Modules from the file system: relative imports, TypeScript compiled on load.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};

use nerv_engine::Modules;
use oxc_sourcemap::SourceMap;
use sha2::{Digest, Sha256};

use crate::{commonjs, packages, typescript};

/// Modules that ship inside nerv, by name.
const BUILTINS: &[(&str, &str)] = &[
    ("nerv:fs", include_str!("js/fs.js")),
    ("nerv:hash", include_str!("js/hash.js")),
    ("nerv:test", include_str!("js/test.js")),
    ("nerv:process", include_str!("js/process.js")),
    ("nerv:fetch", include_str!("js/fetch-public.js")),
    ("nerv:http", include_str!("js/http.js")),
    ("nerv:sqlite", include_str!("js/sqlite.js")),
    ("nerv:ui", include_str!("js/ui.js")),
    ("nerv:internal/fetch", include_str!("js/fetch.js")),
    (
        "nerv:internal/performance",
        include_str!("js/performance.js"),
    ),
    ("nerv:internal/web", include_str!("js/web.js")),
    ("nerv:internal/streams", include_str!("js/streams.js")),
    ("nerv:internal/abortable", include_str!("js/abortable.js")),
    ("nerv:internal/commonjs", include_str!("js/commonjs.js")),
    (
        "nerv:internal/node-process",
        include_str!("js/node-process.js"),
    ),
    ("node:path", include_str!("js/node/path.js")),
    ("node:util", include_str!("js/node/util.js")),
    ("node:events", include_str!("js/node/events.js")),
    ("node:os", include_str!("js/node/os.js")),
    ("node:buffer", include_str!("js/node/buffer.js")),
    ("node:fs", include_str!("js/node/fs.js")),
    ("node:fs/promises", include_str!("js/node/fs-promises.js")),
    ("node:crypto", include_str!("js/node/crypto.js")),
    ("node:module", include_str!("js/node/module.js")),
    ("node:tty", include_str!("js/node/tty.js")),
    ("node:readline", include_str!("js/node/readline.js")),
    ("node:process", include_str!("js/node/process.js")),
    ("node:assert", include_str!("js/node/assert.js")),
    (
        "node:assert/strict",
        include_str!("js/node/assert-strict.js"),
    ),
    ("node:v8", include_str!("js/node/v8.js")),
    (
        "node:child_process",
        include_str!("js/node/child_process.js"),
    ),
    ("nerv:internal/crypto", include_str!("js/crypto.js")),
    ("nerv:internal/url", include_str!("js/url.js")),
    ("nerv:internal/clone", include_str!("js/clone.js")),
    ("nerv:internal/blob", include_str!("js/blob.js")),
    ("nerv:internal/formdata", include_str!("js/formdata.js")),
    ("nerv:internal/intl", include_str!("js/intl.js")),
    ("nerv:internal/locale", include_str!("js/locale.js")),
    ("nerv:internal/navigator", include_str!("js/navigator.js")),
    ("node:url", include_str!("js/node/url.js")),
    (PRELUDE, include_str!("js/prelude.js")),
    (WORKER_SCOPE, include_str!("js/worker-scope.js")),
    ("nerv:internal/worker", include_str!("js/worker.js")),
];

/// Runs before the main module and puts the globals (`fetch` and friends) in place.
pub const PRELUDE: &str = "nerv:prelude";

/// Runs after the prelude in a worker: `self`, `postMessage` and the messages from the parent.
pub const WORKER_SCOPE: &str = "nerv:internal/worker-scope";

/// The main module of a test file is made up: it imports the file, waits for it to finish
/// evaluating, then runs the tests it registered. The name is this prefix and the file path.
pub const TEST_ENTRY: &str = "nerv:test-entry:";

/// Modules only nerv's own modules may import; what is in them can change at any time.
const INTERNAL: &str = "nerv:internal/";

#[derive(Default)]
pub struct FileModules {
    // Source maps of compiled modules, kept to point stack frames back at the source.
    maps: RefCell<HashMap<String, SourceMap<'static>>>,
    // Lets scripts import the internal modules too; nerv's own tests need it.
    expose_internals: bool,
    // CommonJS files, loaded as an ES module that imports the CommonJS loader.
    commonjs: RefCell<HashSet<String>>,
    // Where compiled code is kept between runs; none when NERV_NO_CACHE=1 or there is no home.
    cache: Option<PathBuf>,
    // Shipped with the app and read before the cache; PULSAR_BYTECODE_DIR names it.
    bytecode_dir: Option<PathBuf>,
}

impl FileModules {
    pub fn new() -> Self {
        Self {
            cache: cache_dir(),
            bytecode_dir: provided_bytecode_dir(),
            ..Self::default()
        }
    }

    /// Modules whose scripts may import `nerv:internal/*`, as nerv's own modules do.
    pub fn exposing_internals() -> Self {
        Self {
            expose_internals: true,
            ..Self::new()
        }
    }

    // A file named by the hash of what was compiled and by which nerv, so a changed file or
    // another nerv never reads the wrong one.
    fn cache_file(&self, name: &str, code: &str) -> Option<PathBuf> {
        Some(
            self.cache
                .as_ref()?
                .join(bytecode_file_name(&stable_name(name), code)),
        )
    }
}

/// The name bytecode is keyed by: a module under PULSAR_ROOT is named relative to it, so
/// the same file has the same name on every machine the app is installed on.
pub fn stable_name(name: &str) -> String {
    let Some(root) = std::env::var_os("PULSAR_ROOT").map(PathBuf::from) else {
        return name.to_string();
    };

    // Module names are canonical, so the root is compared in its canonical form too
    // (a symlinked home or a Windows \\?\ prefix would otherwise never match).
    let root = std::fs::canonicalize(&root).unwrap_or(root);

    let Ok(relative) = Path::new(name).strip_prefix(&root) else {
        return name.to_string();
    };

    relative
        .components()
        .map(|part| part.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/")
}

/// Bumped when the way bytecode is serialized changes shape, so old files are ignored.
/// 2: import attributes are part of a serialized module (quickjs BC_VERSION 30).
const BYTECODE_FORMAT: u32 = 2;

/// The name a compiled file's bytecode is kept under: nerv's version, the format and the
/// hash of what was compiled. Public so an app can write PULSAR_BYTECODE_DIR ahead of time.
pub fn bytecode_file_name(name: &str, code: &str) -> String {
    let mut hasher = Sha256::new();

    hasher.update(env!("CARGO_PKG_VERSION"));
    hasher.update([0]);
    hasher.update(BYTECODE_FORMAT.to_le_bytes());
    hasher.update([0]);
    hasher.update(name);
    hasher.update([0]);
    hasher.update(code);

    let key: String = hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();

    format!(
        "nerv-{}-{BYTECODE_FORMAT}-{key}.qbc",
        env!("CARGO_PKG_VERSION")
    )
}

/// The app's own directory of precompiled bytecode, when it ships one.
fn provided_bytecode_dir() -> Option<PathBuf> {
    std::env::var_os("PULSAR_BYTECODE_DIR").map(PathBuf::from)
}

/// `$XDG_CACHE_HOME/nerv/bytecode`, or `~/.cache/nerv/bytecode`.
fn cache_dir() -> Option<PathBuf> {
    if std::env::var_os("NERV_NO_CACHE").is_some_and(|value| value == "1") {
        return None;
    }

    let base = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".cache")))?;

    Some(base.join("nerv").join("bytecode"))
}

impl Modules for FileModules {
    fn resolve(&self, base: &str, specifier: &str) -> Result<String, String> {
        if specifier.starts_with(INTERNAL) {
            let wrapper = specifier == commonjs::LOADER && self.commonjs.borrow().contains(base);

            // nerv's own modules: its builtins, Node's copies among them, and the modules the
            // engine makes up to load one (`nerv:lazy:*`, `nerv:sync:*`).
            let own = base.starts_with("nerv:") || builtin(base).is_some();

            if !own && !wrapper && !self.expose_internals {
                return Err(format!(
                    "'{specifier}' is internal to nerv; use the public nerv:* modules"
                ));
            }

            // Some of them belong to the engine, which loads them by this name.
            return Ok(specifier.to_string());
        }

        if let Some((name, _)) = builtin(specifier) {
            return Ok(name.to_string());
        }

        if let Some(name) = node_builtin(specifier) {
            return Ok(name);
        }

        // Code written for Bun imports these by Bun's names; nerv's have the same shape.
        if let Some(name) = bun_builtin(specifier) {
            return Ok(name.to_string());
        }

        if specifier.starts_with("node:") {
            return Err(format!(
                "Node's module '{specifier}' is not here yet; nerv has its own: nerv:fs, \
                 nerv:process, nerv:hash"
            ));
        }

        // A file URL, as `import(pathToFileURL(path).href)` gives, names a path.
        if specifier.starts_with("file:") {
            let path = url::Url::parse(specifier)
                .ok()
                .and_then(|url| url.to_file_path().ok())
                .ok_or_else(|| format!("'{specifier}' is not a file URL nerv can open"))?;

            return find(&normalize(&path)).map(|path| path.to_string_lossy().into_owned());
        }

        let dir = Path::new(base).parent().unwrap_or(Path::new("/"));

        if !is_path(specifier) {
            return packages::resolve(dir, specifier, packages::Mode::Import)
                .map(|path| path.to_string_lossy().into_owned());
        }

        find(&normalize(&dir.join(specifier))).map(|path| path.to_string_lossy().into_owned())
    }

    fn load(&self, name: &str) -> Result<String, String> {
        if let Some((_, code)) = builtin(name) {
            return Ok(code.to_string());
        }

        if let Some(file) = name.strip_prefix(TEST_ENTRY) {
            return Ok(test_entry(file));
        }

        let path = Path::new(name);
        let source =
            std::fs::read_to_string(path).map_err(|err| format!("cannot read {name}: {err}"))?;

        if path
            .extension()
            .is_some_and(|extension| extension == "json")
        {
            let quoted = serde_json::Value::from(source).to_string();

            return Ok(format!("export default JSON.parse({quoted});\n"));
        }

        if !typescript::is_typescript(path) {
            if let Some(wrapper) = commonjs::wrapper(path, &source) {
                self.commonjs.borrow_mut().insert(name.to_string());

                return Ok(wrapper);
            }

            return Ok(source);
        }

        let compiled = typescript::compile(path, &source)?;

        self.maps
            .borrow_mut()
            .insert(name.to_string(), compiled.map);

        Ok(compiled.code)
    }

    fn bytecode(&self, name: &str, code: &str) -> Option<Vec<u8>> {
        let file = bytecode_file_name(&stable_name(name), code);

        if let Some(dir) = &self.bytecode_dir
            && let Ok(bytes) = std::fs::read(dir.join(&file))
        {
            return Some(bytes);
        }

        std::fs::read(self.cache.as_ref()?.join(file)).ok()
    }

    fn keep_bytecode(&self, name: &str, code: &str, bytecode: &[u8]) {
        let Some(file) = self.cache_file(name, code) else {
            return;
        };

        // Written beside and renamed into place, so a run that reads it never sees half of it.
        // A cache that cannot be written only means the next run parses again.
        let partial = file.with_extension(format!("{}.part", std::process::id()));
        let written = file
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(&partial, bytecode))
            .and_then(|()| std::fs::rename(&partial, &file));

        if written.is_err() {
            let _ = std::fs::remove_file(&partial);
        }
    }

    fn original_position(&self, name: &str, line: u32, column: u32) -> Option<(u32, u32)> {
        let maps = self.maps.borrow();
        let map = maps.get(name)?;
        let table = map.generate_lookup_table();

        // Source maps count from 0, stack frames from 1.
        let token = map.lookup_token(&table, line.checked_sub(1)?, column.checked_sub(1)?)?;

        Some((token.get_src_line() + 1, token.get_src_col() + 1))
    }
}

fn test_entry(file: &str) -> String {
    let mut quoted = String::from('"');

    for ch in file.chars() {
        match ch {
            '"' | '\\' => {
                quoted.push('\\');
                quoted.push(ch);
            }
            '\n' => quoted.push_str("\\n"),
            '\r' => quoted.push_str("\\r"),
            '\u{2028}' => quoted.push_str("\\u2028"),
            '\u{2029}' => quoted.push_str("\\u2029"),
            _ => quoted.push(ch),
        }
    }

    quoted.push('"');

    format!("import {quoted};\nimport {{ runAll }} from \"nerv:test\";\n\nawait runAll();\n")
}

/// The name of nerv's copy of a Node module, for `node:path` and plain `path` alike: as in
/// Node, a module of Node wins over a package of the same name.
pub(crate) fn node_builtin(specifier: &str) -> Option<String> {
    let name = format!(
        "node:{}",
        specifier.strip_prefix("node:").unwrap_or(specifier)
    );

    builtin(&name).map(|(name, _)| name.to_string())
}

/// nerv's module for one of Bun's: the same shape under nerv's name. The
/// test framework and sqlite stay reachable by Bun's names, which the tests
/// of both repositories import; the Bun global is gone.
pub(crate) fn bun_builtin(specifier: &str) -> Option<&'static str> {
    match specifier {
        "bun:sqlite" => Some("nerv:sqlite"),
        "bun:test" => Some("nerv:test"),
        _ => None,
    }
}

/// Whether `specifier` names one of nerv's public modules (`nerv:fs`, not the internal ones).
pub(crate) fn is_public_builtin(specifier: &str) -> bool {
    specifier.starts_with("nerv:")
        && !specifier.starts_with(INTERNAL)
        && builtin(specifier).is_some()
}

fn builtin(name: &str) -> Option<(&'static str, &'static str)> {
    BUILTINS
        .iter()
        .copied()
        .find(|(builtin, _)| *builtin == name)
}

fn is_path(specifier: &str) -> bool {
    specifier.starts_with("./") || specifier.starts_with("../") || specifier.starts_with('/')
}

// Only for the path in messages and the lookup; canonicalize settles symlinks afterwards.
pub(crate) fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();

    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }

    out
}

/// What a path without its extension may stand for, in this order, as Bun and bundlers
/// read it: code built for them imports `./types` and means `./types.js`.
const EXTENSIONS: [&str; 5] = ["ts", "tsx", "js", "mjs", "mts"];

/// The real path of a module file. TypeScript code imports its own files as `./x.js`, so
/// a missing `.js` falls back to the `.ts` next to it; a path with no such file is tried
/// with the usual extensions, and a directory by its `index` file.
pub(crate) fn find(path: &Path) -> Result<PathBuf, String> {
    if path.is_file() {
        return real(path);
    }

    let is_js = path.extension().is_some_and(|extension| extension == "js");

    if is_js && path.with_extension("ts").is_file() {
        return real(&path.with_extension("ts"));
    }

    let mut candidates = EXTENSIONS
        .map(|extension| {
            let mut name = path.as_os_str().to_owned();

            name.push(format!(".{extension}"));

            PathBuf::from(name)
        })
        .to_vec();

    candidates.extend(EXTENSIONS.map(|extension| path.join(format!("index.{extension}"))));

    match candidates.iter().find(|candidate| candidate.is_file()) {
        Some(found) => real(found),
        None => Err(format!("cannot find module {}", path.display())),
    }
}

fn real(path: &Path) -> Result<PathBuf, String> {
    std::fs::canonicalize(path).map_err(|error| format!("cannot read {}: {error}", path.display()))
}
