//! The nearest tsconfig.json's compiler options, read once per file so a JSX
//! transform follows what the project asked for: `jsx`, `jsxImportSource`,
//! `jsxFactory` and `jsxFragmentFactory`.

use std::path::Path;

use oxc::transformer::JsxRuntime;

pub struct CompilerOptions {
    pub jsx: Option<String>,
    pub jsx_import_source: Option<String>,
    pub jsx_factory: Option<String>,
    pub jsx_fragment_factory: Option<String>,
}

/// The JSX transform settings a tsconfig asks for, as oxc's options.
pub struct JsxSettings {
    pub runtime: JsxRuntime,
    pub import_source: Option<String>,
    pub pragma: Option<String>,
    pub pragma_frag: Option<String>,
    pub development: bool,
}

/// Walks up from the file to the root; the first tsconfig.json wins.
pub fn find(path: &Path) -> Option<CompilerOptions> {
    let mut dir = path.parent()?.to_path_buf();

    loop {
        let file = dir.join("tsconfig.json");

        if file.is_file() {
            if let Some(options) = read(&file) {
                return Some(options);
            }
        }

        if !dir.pop() {
            return None;
        }
    }
}

fn read(path: &Path) -> Option<CompilerOptions> {
    let text = std::fs::read_to_string(path).ok()?;
    // tsconfig.json is JSONC: comments are allowed and must not stop the parse.
    let value: serde_json::Value = serde_json::from_str(&strip_comments(&text)).ok()?;
    let options = value.get("compilerOptions")?;

    let string = |name: &str| {
        options
            .get(name)
            .and_then(|value| value.as_str())
            .map(String::from)
    };

    Some(CompilerOptions {
        jsx: string("jsx"),
        jsx_import_source: string("jsxImportSource"),
        jsx_factory: string("jsxFactory"),
        jsx_fragment_factory: string("jsxFragmentFactory"),
    })
}

/// Removes `//` and `/* */` comments, keeping the ones inside strings.
fn strip_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text.chars().peekable();
    let mut in_string = false;
    let mut escaped = false;

    while let Some(c) = rest.next() {
        if in_string {
            out.push(c);

            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_string = false;
            }

            continue;
        }

        if c == '"' {
            in_string = true;
            out.push(c);

            continue;
        }

        if c == '/' {
            if rest.peek() == Some(&'/') {
                while let Some(n) = rest.next() {
                    if n == '\n' {
                        out.push('\n');

                        break;
                    }
                }

                continue;
            }

            if rest.peek() == Some(&'*') {
                rest.next();

                while let Some(n) = rest.next() {
                    if n == '*' && rest.peek() == Some(&'/') {
                        rest.next();

                        break;
                    }
                }

                continue;
            }
        }

        out.push(c);
    }

    out
}

/// The settings for a file with no tsconfig options at all: oxc's defaults.
pub fn default_jsx() -> JsxSettings {
    JsxSettings {
        runtime: JsxRuntime::default(),
        import_source: None,
        pragma: None,
        pragma_frag: None,
        development: false,
    }
}

pub fn jsx(options: Option<&CompilerOptions>) -> JsxSettings {
    let Some(options) = options else {
        return default_jsx();
    };

    let jsx = options.jsx.as_deref();

    if jsx == Some("react-jsx") || jsx == Some("react-jsxdev") {
        return JsxSettings {
            runtime: JsxRuntime::Automatic,
            import_source: Some(
                options
                    .jsx_import_source
                    .clone()
                    .unwrap_or_else(|| "react".into()),
            ),
            pragma: options.jsx_factory.clone(),
            pragma_frag: options.jsx_fragment_factory.clone(),
            development: jsx == Some("react-jsxdev"),
        };
    }

    if jsx == Some("react") {
        return JsxSettings {
            runtime: JsxRuntime::Classic,
            import_source: None,
            pragma: Some(
                options
                    .jsx_factory
                    .clone()
                    .unwrap_or_else(|| "React.createElement".into()),
            ),
            pragma_frag: Some(
                options
                    .jsx_fragment_factory
                    .clone()
                    .unwrap_or_else(|| "React.Fragment".into()),
            ),
            development: false,
        };
    }

    default_jsx()
}
