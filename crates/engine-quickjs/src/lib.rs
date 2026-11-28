//! QuickJS-ng behind nerv's engine trait. Everything that touches the engine lives here.

mod console;
mod modules;
mod stack;

use std::rc::Rc;

use nerv_engine::{Engine, Modules, Output, ScriptError};
use rquickjs::{Context, Ctx, Error, Module, Runtime};

pub struct QuickJs {
    // The context borrows from the runtime inside QuickJS, so the runtime has to outlive it.
    context: Context,
    _runtime: Runtime,
    modules: Rc<dyn Modules>,
}

impl QuickJs {
    pub fn new(output: Output, modules: Rc<dyn Modules>) -> Result<Self, ScriptError> {
        let runtime = Runtime::new().map_err(engine_error)?;

        runtime.set_loader(
            modules::HostResolver::new(modules.clone()),
            modules::HostLoader::new(modules.clone()),
        );

        let context = Context::full(&runtime).map_err(engine_error)?;

        context.with(|ctx| {
            console::install(&ctx, output, modules.clone())
                .map_err(|err| failure(&ctx, err, modules.as_ref()))
        })?;

        Ok(Self {
            context,
            _runtime: runtime,
            modules,
        })
    }
}

impl Engine for QuickJs {
    fn run_main(&mut self, name: &str) -> Result<(), ScriptError> {
        let code = self.modules.load(name).map_err(ScriptError::new)?;
        let modules = self.modules.as_ref();

        self.context.with(|ctx| {
            Module::evaluate(ctx.clone(), name, code)
                .and_then(|promise| promise.finish::<()>())
                .map_err(|err| failure(&ctx, err, modules))
        })
    }
}

/// Turns an engine error into what the user sees; a JS exception is rendered with its stack.
fn failure(ctx: &Ctx<'_>, err: Error, modules: &dyn Modules) -> ScriptError {
    if !matches!(err, Error::Exception) {
        return engine_error(err);
    }

    ScriptError::new(console::describe_uncaught(ctx.catch(), modules))
}

fn engine_error(err: Error) -> ScriptError {
    ScriptError::new(err.to_string())
}
