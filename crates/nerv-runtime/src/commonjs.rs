//! CommonJS: packages written with `require` and `module.exports`. A file is CommonJS when
//! it ends in `.cjs`, or when it sits in `node_modules`, has no `import` or `export` and its
//! package is not `"type": "module"`; code of the script itself is always an ES module.
//!
//! An `import` of such a file gets a small ES module that runs it through `require` and
//! exports `module.exports` as the default. The named exports are found by reading the
//! code, as Node does: `exports.x = `, `module.exports = { x }`, `Object.defineProperty(
//! exports, "x", ...)`, and the names of a `require` it re-exports whole.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use oxc::allocator::Allocator;
use oxc::ast::ast::{
    Argument, AssignmentExpression, CallExpression, Expression, ObjectPropertyKind,
};
use oxc::ast_visit::{Visit, walk};
use oxc::parser::Parser;
use oxc::span::SourceType;

use crate::packages::{self, Mode};

/// The module the ES wrappers import their loader from.
pub const LOADER: &str = "nerv:internal/commonjs";

/// Node's modules that CommonJS code tends to ask for; none of them is here.
const NODE_BUILTINS: [&str; 24] = [
    "assert",
    "buffer",
    "child_process",
    "cluster",
    "crypto",
    "dgram",
    "dns",
    "events",
    "fs",
    "http",
    "http2",
    "https",
    "module",
    "net",
    "os",
    "path",
    "process",
    "querystring",
    "readline",
    "stream",
    "tty",
    "url",
    "util",
    "zlib",
];

/// What `require` found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    CommonJs,
    Json,
    Module,
    /// One of nerv's modules, or its copy of one of Node's.
    Builtin,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Self::CommonJs => "commonjs",
            Self::Json => "json",
            Self::Module => "module",
            Self::Builtin => "builtin",
        }
    }
}

/// What reading a file found: whether it is CommonJS, and if so its export names and the
/// `require`s it re-exports whole.
struct Analysis {
    commonjs: bool,
    names: BTreeSet<String>,
    reexports: Vec<String>,
}

/// Whether the file is CommonJS by its place and name alone, before its code is read:
/// `Some(answer)`, or `None` when the code decides.
fn commonjs_by_place(path: &Path) -> Option<bool> {
    match path.extension().and_then(|extension| extension.to_str()) {
        Some("cjs" | "cts") => return Some(true),
        Some("js") => {}
        _ => return Some(false),
    }

    let in_packages = path
        .components()
        .any(|component| component.as_os_str() == "node_modules");

    if !in_packages || package_type(path).as_deref() == Some("module") {
        return Some(false);
    }

    None
}

/// The `type` of the package the file belongs to: the nearest `package.json` above it.
fn package_type(path: &Path) -> Option<String> {
    let manifest = path
        .ancestors()
        .skip(1)
        .map(|dir| dir.join("package.json"))
        .find(|manifest| manifest.is_file())?;

    let text = std::fs::read_to_string(manifest).ok()?;
    let value: serde_json::Value = serde_json::from_str(&text).ok()?;

    value.get("type")?.as_str().map(str::to_string)
}

fn analyze(path: &Path, source: &str) -> Analysis {
    let decided = commonjs_by_place(path);

    let mut analysis = Analysis {
        commonjs: decided.unwrap_or(false),
        names: BTreeSet::new(),
        reexports: Vec::new(),
    };

    if decided == Some(false) {
        return analysis;
    }

    let allocator = Allocator::default();
    let parsed = Parser::new(&allocator, source, SourceType::cjs()).parse();

    if decided.is_none() {
        // Code that parses only as a script (`with`, a top-level `return`) is CommonJS too.
        let arena = Allocator::default();
        let module = Parser::new(&arena, source, SourceType::mjs()).parse();

        analysis.commonjs = module.fatal_error
            || module.diagnostics.has_errors()
            || !module.module_record.has_module_syntax;
    }

    if !analysis.commonjs {
        return analysis;
    }

    let mut finder = Finder::default();

    finder.visit_program(&parsed.program);
    finder.names.remove("default");
    analysis.names = finder.names;
    analysis.reexports = finder.reexports;

    analysis
}

/// Collects what a CommonJS file exports, wherever in the file it happens.
#[derive(Default)]
struct Finder {
    names: BTreeSet<String>,
    reexports: Vec<String>,
}

impl<'a> Visit<'a> for Finder {
    fn visit_assignment_expression(&mut self, it: &AssignmentExpression<'a>) {
        if let Some(member) = it.left.as_member_expression() {
            let object = member.object();

            if is_exports(object)
                && let Some(name) = member.static_property_name().and_then(|name| name.as_str())
            {
                self.names.insert(name.to_string());
            }

            if object.is_specific_id("module")
                && member.static_property_name().and_then(|name| name.as_str()) == Some("exports")
            {
                self.whole(&it.right);
            }
        }

        walk::walk_assignment_expression(self, it);
    }

    fn visit_call_expression(&mut self, it: &CallExpression<'a>) {
        let arguments: Vec<Option<&Expression<'a>>> =
            it.arguments.iter().map(Argument::as_expression).collect();

        // Object.defineProperty(exports, "name", ...), as compilers write a getter.
        if it
            .callee
            .is_specific_member_access("Object", "defineProperty")
            && let [Some(target), Some(Expression::StringLiteral(name)), ..] = arguments.as_slice()
            && is_exports(target)
            && let Some(name) = name.value.as_str()
        {
            self.names.insert(name.to_string());
        }

        // __exportStar(require("x"), exports) and __export(require("x")), from TypeScript.
        let star = it.callee.is_specific_id("__exportStar") || it.callee.is_specific_id("__export");

        if star && let Some(Some(first)) = arguments.first() {
            self.reexport(first);
        }

        walk::walk_call_expression(self, it);
    }
}

impl Finder {
    /// `module.exports = ...`: the keys of an object literal, or a re-exported `require`.
    fn whole(&mut self, value: &Expression<'_>) {
        if let Expression::ObjectExpression(object) = value.without_parentheses() {
            for property in &object.properties {
                if let ObjectPropertyKind::ObjectProperty(property) = property
                    && let Some(name) = property.key.static_name()
                    && let Some(name) = name.as_str()
                {
                    self.names.insert(name.to_string());
                }
            }

            return;
        }

        self.reexport(value);
    }

    fn reexport(&mut self, value: &Expression<'_>) {
        if let Expression::CallExpression(call) = value.without_parentheses()
            && let Some(specifier) = call.common_js_require()
            && let Some(specifier) = specifier.value.as_str()
        {
            self.reexports.push(specifier.to_string());
        }
    }
}

/// `exports` or `module.exports`.
fn is_exports(expression: &Expression<'_>) -> bool {
    expression.is_specific_id("exports")
        || expression.is_specific_member_access("module", "exports")
}

/// The ES module an `import` of a CommonJS file gets in its place, or `None` when the file
/// is an ES module itself.
pub fn wrapper(path: &Path, source: &str) -> Option<String> {
    let analysis = analyze(path, source);

    if !analysis.commonjs {
        return None;
    }

    let mut names = analysis.names;
    let mut seen = BTreeSet::from([path.to_path_buf()]);

    reexported_names(path, &analysis.reexports, &mut names, &mut seen);

    let quoted = |text: &str| serde_json::Value::from(text).to_string();
    let named: Vec<&String> = names.iter().filter(|name| is_identifier(name)).collect();

    let mut code = format!(
        "import {{ load }} from {};\nconst cjs = load({});\nexport default cjs;\n",
        quoted(LOADER),
        quoted(&path.to_string_lossy()),
    );

    for (index, name) in named.iter().enumerate() {
        code.push_str(&format!("const e{index} = cjs[{}];\n", quoted(name)));
        code.push_str(&format!("export {{ e{index} as {name} }};\n"));
    }

    Some(code)
}

/// Adds the names of the files re-exported whole, through their own re-exports too.
fn reexported_names(
    from: &Path,
    specifiers: &[String],
    names: &mut BTreeSet<String>,
    seen: &mut BTreeSet<PathBuf>,
) {
    for specifier in specifiers {
        let Ok((path, Kind::CommonJs)) = resolve(from, specifier) else {
            continue;
        };

        if !seen.insert(path.clone()) {
            continue;
        }

        let Ok(source) = std::fs::read_to_string(&path) else {
            continue;
        };

        let analysis = analyze(&path, &source);

        names.extend(analysis.names);
        reexported_names(&path, &analysis.reexports, names, seen);
    }
}

fn is_identifier(name: &str) -> bool {
    const RESERVED: [&str; 8] = [
        "default", "class", "function", "var", "let", "const", "import", "export",
    ];

    let mut characters = name.chars();

    let Some(first) = characters.next() else {
        return false;
    };

    let head = first.is_alphabetic() || first == '_' || first == '$';
    let tail = characters
        .all(|character| character.is_alphanumeric() || character == '_' || character == '$');

    head && tail && !RESERVED.contains(&name)
}

/// What `require(specifier)` in the file `from` loads, as Node finds it.
pub fn resolve(from: &Path, specifier: &str) -> Result<(PathBuf, Kind), String> {
    if crate::modules::is_public_builtin(specifier) {
        return Ok((PathBuf::from(specifier), Kind::Builtin));
    }

    if let Some(name) = crate::modules::bun_builtin(specifier) {
        return Ok((PathBuf::from(name), Kind::Builtin));
    }

    if let Some(name) = crate::modules::node_builtin(specifier) {
        return Ok((PathBuf::from(name), Kind::Builtin));
    }

    let bare = specifier.strip_prefix("node:").unwrap_or(specifier);

    if specifier.starts_with("node:") || NODE_BUILTINS.contains(&bare) {
        return Err(format!("Node's module '{bare}' is not here yet"));
    }

    let dir = from.parent().unwrap_or(Path::new("/"));

    let path = if is_path(specifier) {
        file(&crate::modules::normalize(&dir.join(specifier)))?
    } else {
        packages::resolve(dir, specifier, Mode::Require)?
    };

    let kind = kind_of(&path);

    Ok((path, kind))
}

fn is_path(specifier: &str) -> bool {
    specifier.starts_with("./")
        || specifier.starts_with("../")
        || specifier.starts_with('/')
        || specifier == "."
        || specifier == ".."
}

/// A file as `require` finds it: as it is, with `.js`, `.json` or `.cjs` added, or a
/// directory by its `package.json` main or its `index` file.
pub fn file(path: &Path) -> Result<PathBuf, String> {
    let with = |suffix: &str| {
        let mut name = path.as_os_str().to_owned();

        name.push(suffix);

        PathBuf::from(name)
    };

    let mut candidates = vec![path.to_path_buf(), with(".js"), with(".json"), with(".cjs")];

    if path.is_dir()
        && let Some(main) = main_of(path)
    {
        let main = crate::modules::normalize(&path.join(main));

        candidates.extend([
            main.clone(),
            main.with_extension("js"),
            main.join("index.js"),
        ]);
    }

    candidates.extend([path.join("index.js"), path.join("index.json")]);

    let found = candidates
        .into_iter()
        .find(|candidate| candidate.is_file())
        .ok_or_else(|| format!("cannot find module {}", path.display()))?;

    std::fs::canonicalize(&found)
        .map_err(|error| format!("cannot read {}: {error}", found.display()))
}

fn main_of(dir: &Path) -> Option<String> {
    let text = std::fs::read_to_string(dir.join("package.json")).ok()?;
    let value: serde_json::Value = serde_json::from_str(&text).ok()?;

    value.get("main")?.as_str().map(str::to_string)
}

fn kind_of(path: &Path) -> Kind {
    if path
        .extension()
        .is_some_and(|extension| extension == "json")
    {
        return Kind::Json;
    }

    let Ok(source) = std::fs::read_to_string(path) else {
        // It cannot be read; loading it says why.
        return Kind::CommonJs;
    };

    if analyze(path, &source).commonjs {
        return Kind::CommonJs;
    }

    Kind::Module
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(source: &str) -> Vec<String> {
        let path = Path::new("/x/node_modules/p/index.cjs");
        let analysis = analyze(path, source);

        assert!(analysis.commonjs);

        analysis
            .names
            .into_iter()
            .chain(analysis.reexports)
            .collect()
    }

    #[test]
    fn export_names_are_read_from_the_code() {
        assert_eq!(
            names("exports.a = 1; exports['b'] = 2; module.exports.c = 3"),
            ["a", "b", "c"]
        );
        assert_eq!(
            names("module.exports = { x, y: 1, 'z'() {}, ...rest }"),
            ["x", "y", "z"]
        );
        assert_eq!(
            names("Object.defineProperty(exports, 'g', { get() {} }); exports.default = 1"),
            ["g"]
        );
        assert_eq!(names("module.exports = require('./other')"), ["./other"]);
        assert_eq!(names("__exportStar(require('./a'), exports)"), ["./a"]);
    }

    #[test]
    fn identifiers_are_told_from_other_names() {
        assert!(is_identifier("camelCase_$1"));
        assert!(!is_identifier("1x"));
        assert!(!is_identifier("a-b"));
        assert!(!is_identifier("default"));
    }
}
