//! Bare imports: `import x from "pkg"` finds `node_modules/pkg` in the importing file's
//! directory or above it, then the file through `package.json`, the way Node does for ES
//! modules: `exports` (with subpaths, `*` patterns and conditions), else `module`, `main`
//! or `index.js`. `require` finds packages the same way, with its own conditions and `main`.

use std::path::{Path, PathBuf};

use serde_json::Value;

/// Who asks: an `import` or a `require`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Import,
    Require,
}

impl Mode {
    /// The conditions nerv answers to in `exports`, besides `default`. `node` is not one of
    /// them: code under it expects Node's own modules, which are not here.
    fn conditions(self) -> [&'static str; 2] {
        match self {
            Self::Import => ["nerv", "import"],
            Self::Require => ["nerv", "require"],
        }
    }

    /// The fields that name the entry of a package without `exports`.
    fn entry_fields(self) -> &'static [&'static str] {
        match self {
            Self::Import => &["module", "main"],
            Self::Require => &["main"],
        }
    }
}

/// The file that `specifier` names, imported or required from a file in `dir`.
pub fn resolve(dir: &Path, specifier: &str, mode: Mode) -> Result<PathBuf, String> {
    let (name, subpath) = split(specifier)?;
    let root = find_package(dir, name).ok_or_else(|| {
        format!(
            "cannot find package '{name}' in node_modules above {}",
            dir.display()
        )
    })?;

    let manifest = read_manifest(&root)?;

    if let Some(exports) = manifest
        .as_ref()
        .and_then(|manifest| manifest.get("exports"))
    {
        let target = exported(exports, &subpath, mode).ok_or_else(|| {
            format!("'{subpath}' is not exported by package '{name}' (see its package.json)")
        })?;

        return inside(&root, &target, name, mode);
    }

    if subpath != "." {
        return inside(&root, &subpath, name, mode);
    }

    let entry = manifest.as_ref().and_then(|manifest| {
        mode.entry_fields()
            .iter()
            .find_map(|field| manifest.get(*field)?.as_str())
    });

    inside(&root, entry.unwrap_or("index.js"), name, mode)
}

/// The package name and the subpath in it: `@a/b/c` is `@a/b` and `./c`.
fn split(specifier: &str) -> Result<(&str, String), String> {
    let invalid = || format!("'{specifier}' is not a valid package name");
    let parts = if specifier.starts_with('@') { 2 } else { 1 };

    let end = specifier
        .match_indices('/')
        .nth(parts - 1)
        .map_or(specifier.len(), |(index, _)| index);

    let name = &specifier[..end];

    if name.is_empty() || name.ends_with('/') || name.contains('\\') || name.contains('%') {
        return Err(invalid());
    }

    if parts == 2 && !name.contains('/') {
        return Err(invalid());
    }

    let rest = &specifier[end..];

    Ok((name, format!(".{rest}")))
}

fn find_package(dir: &Path, name: &str) -> Option<PathBuf> {
    dir.ancestors()
        .map(|ancestor| ancestor.join("node_modules").join(name))
        .find(|candidate| candidate.is_dir())
}

fn read_manifest(root: &Path) -> Result<Option<Value>, String> {
    let path = root.join("package.json");

    let Ok(text) = std::fs::read_to_string(&path) else {
        return Ok(None);
    };

    serde_json::from_str(&text)
        .map(Some)
        .map_err(|error| format!("cannot read {}: {error}", path.display()))
}

/// The target `exports` gives for the subpath, as a path relative to the package.
fn exported(exports: &Value, subpath: &str, mode: Mode) -> Option<String> {
    // A string, an array or an object of conditions stands for "." alone.
    let only_main = match exports {
        Value::Object(map) => !map.keys().any(|key| key.starts_with('.')),
        _ => true,
    };

    if only_main {
        return (subpath == ".")
            .then(|| target(exports, None, mode))
            .flatten();
    }

    let map = exports.as_object()?;

    if let Some(exact) = map.get(subpath) {
        return target(exact, None, mode);
    }

    // Of the `*` patterns that match, the one with the longest part before the star wins.
    let (pattern, star) = map
        .iter()
        .filter_map(|(key, value)| {
            let (before, after) = key.split_once('*')?;
            let middle = subpath.strip_prefix(before)?.strip_suffix(after)?;

            Some(((before.len(), value), middle))
        })
        .max_by_key(|((length, _), _)| *length)?;

    target(pattern.1, Some(star), mode)
}

/// Follows a target: a `./` path, the first usable entry of an array, or the first
/// condition nerv answers to. `null` means not exported.
fn target(value: &Value, star: Option<&str>, mode: Mode) -> Option<String> {
    match value {
        Value::String(path) => {
            if !path.starts_with("./") {
                return None;
            }

            Some(star.map_or_else(|| path.clone(), |star| path.replace('*', star)))
        }
        Value::Array(items) => items.iter().find_map(|item| target(item, star, mode)),
        Value::Object(conditions) => conditions
            .iter()
            .filter(|(key, _)| {
                key.as_str() == "default" || mode.conditions().contains(&key.as_str())
            })
            .find_map(|(_, value)| target(value, star, mode)),
        _ => None,
    }
}

/// The target as a file in the package. One that climbs out of it is refused.
fn inside(root: &Path, relative: &str, name: &str, mode: Mode) -> Result<PathBuf, String> {
    let path = crate::modules::normalize(&root.join(relative));

    if !path.starts_with(crate::modules::normalize(root)) {
        return Err(format!(
            "package '{name}' points outside itself: {relative}"
        ));
    }

    match mode {
        Mode::Import => crate::modules::find(&path),
        Mode::Require => crate::commonjs::file(&path),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn names_and_subpaths_are_split_like_node() {
        assert_eq!(split("pkg").unwrap(), ("pkg", ".".into()));
        assert_eq!(split("pkg/a/b.js").unwrap(), ("pkg", "./a/b.js".into()));
        assert_eq!(split("@s/pkg").unwrap(), ("@s/pkg", ".".into()));
        assert_eq!(split("@s/pkg/x").unwrap(), ("@s/pkg", "./x".into()));
        assert!(split("@s").is_err());
        assert!(split("a%2fb").is_err());
    }

    #[test]
    fn exports_follow_subpaths_patterns_and_conditions() {
        let exports = json!({
            ".": { "node": "./node.js", "import": "./esm.js", "require": "./cjs.js" },
            "./feature": [{ "worker": "./w.js" }, "./feature.js"],
            "./lib/*": "./dist/*.js",
            "./lib/private/*": null,
            "./data.json": "./data.json",
        });

        assert_eq!(
            exported(&exports, ".", Mode::Import).as_deref(),
            Some("./esm.js")
        );
        assert_eq!(
            exported(&exports, "./feature", Mode::Import).as_deref(),
            Some("./feature.js")
        );
        assert_eq!(
            exported(&exports, "./lib/a/b", Mode::Import).as_deref(),
            Some("./dist/a/b.js")
        );
        assert_eq!(exported(&exports, "./lib/private/x", Mode::Import), None);
        assert_eq!(exported(&exports, "./other", Mode::Import), None);

        assert_eq!(
            exported(&json!("./main.js"), ".", Mode::Import).as_deref(),
            Some("./main.js")
        );
        assert_eq!(exported(&json!("./main.js"), "./x", Mode::Import), None);
        assert_eq!(
            exported(
                &json!({ "require": "./c.js", "default": "./d.js" }),
                ".",
                Mode::Import
            )
            .as_deref(),
            Some("./d.js")
        );
        assert_eq!(
            exported(&json!({ "require": "./c.js" }), ".", Mode::Import),
            None
        );
        assert_eq!(
            exported(&exports, ".", Mode::Require).as_deref(),
            Some("./cjs.js")
        );
        assert_eq!(exported(&json!("../outside.js"), ".", Mode::Import), None);
    }
}
