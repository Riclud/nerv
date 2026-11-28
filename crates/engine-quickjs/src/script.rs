//! `evalScript(code, filename)`: runs code as a classic script, not a module, and gives its
//! value. CommonJS needs it: a file is wrapped in a function and run when it is required,
//! with its own name in the stack.

use rquickjs::context::EvalOptions;
use rquickjs::module::{Declarations, Exports, ModuleDef};
use rquickjs::{Ctx, Function, Result, Value};

/// The engine module that exports `evalScript`.
pub const MODULE: &str = "nerv:internal/script";

pub struct ScriptModule;

impl ModuleDef for ScriptModule {
    fn declare(declarations: &Declarations) -> Result<()> {
        declarations.declare("evalScript")?;

        Ok(())
    }

    fn evaluate<'js>(ctx: &Ctx<'js>, exports: &Exports<'js>) -> Result<()> {
        let function = Function::new(ctx.clone(), eval_script)?.with_name("evalScript")?;

        exports.export("evalScript", function)?;

        Ok(())
    }
}

fn eval_script<'js>(ctx: Ctx<'js>, code: String, filename: String) -> Result<Value<'js>> {
    let mut options = EvalOptions::default();

    options.global = true;
    options.strict = false;
    options.filename = Some(filename);

    ctx.eval_with_options(code, options)
}
