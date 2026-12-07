//! TypeScript to JavaScript with oxc: types are removed, and a source map remembers where
//! every piece came from, so stacks still point at the .ts file.

use std::path::Path;

use oxc::allocator::Allocator;
use oxc::codegen::{Codegen, CodegenOptions};
use oxc::diagnostics::Diagnostics;
use oxc::parser::Parser;
use oxc::semantic::SemanticBuilder;
use oxc::span::SourceType;
use oxc::transformer::{TransformOptions, Transformer};
use oxc_sourcemap::SourceMap;

use crate::tsconfig;

pub struct Compiled {
    pub code: String,
    pub map: SourceMap<'static>,
}

pub fn is_typescript(path: &Path) -> bool {
    let extension = path.extension().and_then(|extension| extension.to_str());

    matches!(extension, Some("ts" | "mts" | "cts" | "tsx"))
}

pub fn compile(path: &Path, source: &str) -> Result<Compiled, String> {
    let allocator = Allocator::default();
    let source_type = SourceType::from_path(path).map_err(|err| err.to_string())?;

    let parsed = Parser::new(&allocator, source, source_type).parse();

    check(path, source, parsed.diagnostics)?;

    let mut program = parsed.program;
    let semantic = SemanticBuilder::new().build(&program);

    check(path, source, semantic.diagnostics)?;

    // The default options only remove TypeScript; modern syntax goes to QuickJS
    // untouched. JSX follows the project's tsconfig: an app written for Pulsar
    // imports its own jsx-runtime, not React's.
    let mut options = TransformOptions::default();
    let settings = tsconfig::jsx(tsconfig::find(path).as_ref());

    options.jsx.runtime = settings.runtime;
    options.jsx.import_source = settings.import_source;
    options.jsx.pragma = settings.pragma;
    options.jsx.pragma_frag = settings.pragma_frag;
    options.jsx.development = settings.development;

    let transformed = Transformer::new(&allocator, path, &options)
        .build_with_scoping(semantic.semantic.into_scoping(), &mut program);

    check(path, source, transformed.diagnostics)?;

    let printed = Codegen::new()
        .with_options(CodegenOptions {
            source_map_path: Some(path.to_path_buf()),
            ..CodegenOptions::default()
        })
        .build(&program);

    let map = printed
        .map
        .ok_or_else(|| format!("{}: no source map was produced", path.display()))?;

    Ok(Compiled {
        code: printed.code,
        map: map.into_owned(),
    })
}

// Warnings do not stop a script; any error does, and all of them are shown at once.
fn check(path: &Path, source: &str, diagnostics: Diagnostics) -> Result<(), String> {
    if !diagnostics.has_errors() {
        return Ok(());
    }

    let rendered: Vec<String> = diagnostics
        .into_vec()
        .into_iter()
        .map(|diagnostic| diagnostic.render_with_source_code(source.to_string()))
        .collect();

    Err(format!("{}:\n{}", path.display(), rendered.join("\n")))
}
