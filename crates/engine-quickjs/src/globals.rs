//! Globals made on first use. `lazyGlobals("nerv:internal/fetch", ["fetch", "Headers"])`
//! puts getters on globalThis; the first read of any of them evaluates that module and
//! replaces every getter with the export of the same name. A script that never touches
//! fetch never compiles it.

use rquickjs::module::{Declarations, Exports, ModuleDef};
use rquickjs::object::{Accessor, Property};
use rquickjs::promise::PromiseState;
use rquickjs::{Ctx, Exception, Function, Object, Result, Value};

/// The engine module that exports `lazyGlobals`; the runtime's prelude imports it.
pub const MODULE: &str = "nerv:internal/globals";

pub struct GlobalsModule;

impl ModuleDef for GlobalsModule {
    fn declare(declarations: &Declarations) -> Result<()> {
        declarations.declare("lazyGlobals")?;

        Ok(())
    }

    fn evaluate<'js>(ctx: &Ctx<'js>, exports: &Exports<'js>) -> Result<()> {
        let function = Function::new(ctx.clone(), lazy_globals)?.with_name("lazyGlobals")?;

        exports.export("lazyGlobals", function)?;

        Ok(())
    }
}

fn lazy_globals<'js>(ctx: Ctx<'js>, module: String, names: Vec<String>) -> Result<()> {
    let globals = ctx.globals();

    for name in &names {
        let get = {
            let module = module.clone();
            let names = names.clone();
            let name = name.clone();

            move |ctx: Ctx<'js>| -> Result<Value<'js>> {
                let exports = load(&ctx, &module)?;

                define(&ctx, &exports, &names)?;
                exports.get(&name)
            }
        };

        // Assigning replaces the getter for good, as with any plain global.
        let set = {
            let name = name.clone();

            move |ctx: Ctx<'js>, value: Value<'js>| define_value(&ctx, &name, value)
        };

        globals.prop(name.as_str(), Accessor::new(get, set).configurable())?;
    }

    Ok(())
}

fn load<'js>(ctx: &Ctx<'js>, name: &str) -> Result<Object<'js>> {
    // The module is reached through an import, never declared here: a script may have
    // imported it already, and a second copy would have classes of its own, so
    // `instanceof` would fail between the global and the import.
    let reexport = format!("export * as namespace from {};", json_string(name));
    let (module, promise) =
        crate::modules::declare(ctx, &format!("nerv:lazy:{name}"), reexport, false)?.eval()?;

    // A getter cannot wait: the module must finish evaluating right away.
    if promise.state() != PromiseState::Resolved {
        let message = format!("{name} must not use top-level await");

        return Err(Exception::throw_internal(ctx, &message));
    }

    module.namespace()?.get("namespace")
}

/// A JS string literal for a module name.
fn json_string(text: &str) -> String {
    let mut quoted = String::from("\"");

    for character in text.chars() {
        match character {
            '"' | '\\' => {
                quoted.push('\\');
                quoted.push(character);
            }
            _ => quoted.push(character),
        }
    }

    quoted.push('"');

    quoted
}

fn define<'js>(ctx: &Ctx<'js>, exports: &Object<'js>, names: &[String]) -> Result<()> {
    for name in names {
        define_value(ctx, name, exports.get(name.as_str())?)?;
    }

    Ok(())
}

fn define_value<'js>(ctx: &Ctx<'js>, name: &str, value: Value<'js>) -> Result<()> {
    let property = Property::from(value).writable().configurable();

    ctx.globals().prop(name, property)
}
