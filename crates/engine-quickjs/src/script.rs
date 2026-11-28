//! What CommonJS needs from the engine. `evalScript(code, filename)` runs code as a classic
//! script and gives its value: a required file is wrapped in a function, with its own name
//! in the stack. `importSync(name)` gives the namespace of a module at once, loading and
//! running it when no import did yet: `require` of an ES module, Node's modules among them.

use std::cell::Cell;

use rquickjs::context::EvalOptions;
use rquickjs::module::{Declarations, Exports, ModuleDef};
use rquickjs::promise::PromiseState;
use rquickjs::{Ctx, Exception, Function, Object, Result, Value};

/// The engine module that exports `evalScript` and `importSync`.
pub const MODULE: &str = "nerv:internal/script";

pub struct ScriptModule;

impl ModuleDef for ScriptModule {
    fn declare(declarations: &Declarations) -> Result<()> {
        declarations.declare("evalScript")?;
        declarations.declare("importSync")?;

        Ok(())
    }

    fn evaluate<'js>(ctx: &Ctx<'js>, exports: &Exports<'js>) -> Result<()> {
        let function = Function::new(ctx.clone(), eval_script)?.with_name("evalScript")?;

        exports.export("evalScript", function)?;
        exports.export(
            "importSync",
            Function::new(ctx.clone(), |ctx: Ctx<'js>, name: String| {
                import_sync(&ctx, &name)
            })?
            .with_name("importSync")?,
        )?;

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

/// The namespace of the module called `name` (already resolved), right away. The module is
/// reached through an import, never declared here: one that was imported already is the
/// same module, so its classes are the same and `instanceof` holds across the two.
pub fn import_sync<'js>(ctx: &Ctx<'js>, name: &str) -> Result<Object<'js>> {
    thread_local! {
        static NEXT: Cell<u64> = const { Cell::new(0) };
    }

    let id = NEXT.with(|next| {
        next.set(next.get() + 1);
        next.get()
    });

    let quoted = rquickjs::String::from_str(ctx.clone(), name)?;
    let quoted: String = ctx
        .json_stringify(quoted)?
        .map_or(Ok(String::new()), |text| text.to_string())?;

    let reexport = format!("export * as namespace from {quoted};");
    let (module, promise) =
        crate::modules::declare(ctx, &format!("nerv:sync:{id}"), reexport, false)?.eval()?;

    match promise.state() {
        PromiseState::Resolved => module.namespace()?.get("namespace"),
        // `result` throws the reason again, so it goes on as the error of this call.
        PromiseState::Rejected => match promise.result::<Value>() {
            Some(Err(error)) => Err(error),
            _ => Err(Exception::throw_internal(
                ctx,
                &format!("{name} failed to load"),
            )),
        },
        PromiseState::Pending => {
            let error = Exception::from_message(
                ctx.clone(),
                &format!("{name} uses top-level await, so it cannot be loaded at once"),
            )?;

            error.set("code", "ERR_REQUIRE_ASYNC_MODULE")?;

            Err(ctx.throw(error.into_value()))
        }
    }
}
