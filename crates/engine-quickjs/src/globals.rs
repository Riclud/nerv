//! Globals made on first use. `lazyGlobals("nerv:internal/fetch", ["fetch", "Headers"])`
//! puts getters on globalThis; the first read of any of them evaluates that module and
//! replaces every getter with the export of the same name. A script that never touches
//! fetch never compiles it.

use rquickjs::module::{Declarations, Exports, ModuleDef};
use rquickjs::object::{Accessor, Property};
use rquickjs::{Ctx, Function, Object, Result, Value};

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
                let exports = crate::script::import_sync(&ctx, &module)?;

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
