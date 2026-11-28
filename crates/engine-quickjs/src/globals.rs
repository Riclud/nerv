//! Globals made on first use. `lazyGlobals("nerv:internal/fetch", ["fetch", "Headers"])`
//! puts getters on globalThis; the first read of any of them evaluates that module and
//! replaces every getter with the export of the same name. A script that never touches
//! fetch never compiles it.

use std::rc::Rc;

use nerv_engine::Modules;
use rquickjs::module::{Declarations, Exports, ModuleDef};
use rquickjs::object::{Accessor, Property};
use rquickjs::promise::PromiseState;
use rquickjs::{Ctx, Exception, Function, JsLifetime, Object, Result, Value};

/// The engine module that exports `lazyGlobals`; the runtime's prelude imports it.
pub const MODULE: &str = "nerv:internal/globals";

pub struct GlobalsUserData {
    modules: Rc<dyn Modules>,
}

unsafe impl<'js> JsLifetime<'js> for GlobalsUserData {
    type Changed<'to> = GlobalsUserData;
}

pub fn install(ctx: &Ctx<'_>, modules: Rc<dyn Modules>) -> Result<()> {
    ctx.store_userdata(GlobalsUserData { modules })
        .map(|_| ())
        .map_err(|_| Exception::throw_internal(ctx, "globals were installed twice"))
}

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
    let data = ctx
        .userdata::<GlobalsUserData>()
        .ok_or_else(|| Exception::throw_internal(ctx, "globals are not installed"))?;

    let code = data
        .modules
        .load(name)
        .map_err(|message| Exception::throw_internal(ctx, &message))?;

    let (module, promise) = crate::modules::declare(ctx, name, code, false)?.eval()?;

    // A getter cannot wait: the module must finish evaluating right away.
    if promise.state() != PromiseState::Resolved {
        let message = format!("{name} must not use top-level await");

        return Err(Exception::throw_internal(ctx, &message));
    }

    module.namespace()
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
