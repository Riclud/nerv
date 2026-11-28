//! QuickJS-ng behind nerv's engine trait. Everything that touches the engine lives here.

mod console;

use nerv_engine::{Engine, Output, ScriptError};
use rquickjs::{Context, Ctx, Error, Module, Runtime};

pub struct QuickJs {
    // The context borrows from the runtime inside QuickJS, so the runtime has to outlive it.
    context: Context,
    _runtime: Runtime,
}

impl QuickJs {
    pub fn new(output: Output) -> Result<Self, ScriptError> {
        let runtime = Runtime::new().map_err(engine_error)?;
        let context = Context::full(&runtime).map_err(engine_error)?;

        context.with(|ctx| console::install(&ctx, output).map_err(|err| failure(&ctx, err)))?;

        Ok(Self {
            context,
            _runtime: runtime,
        })
    }
}

impl Engine for QuickJs {
    fn run_module(&mut self, name: &str, source: &str) -> Result<(), ScriptError> {
        self.context.with(|ctx| {
            Module::evaluate(ctx.clone(), name, source)
                .and_then(|promise| promise.finish::<()>())
                .map_err(|err| failure(&ctx, err))
        })
    }
}

/// Turns an engine error into what the user sees; a JS exception is rendered with its stack.
fn failure(ctx: &Ctx<'_>, err: Error) -> ScriptError {
    if !matches!(err, Error::Exception) {
        return engine_error(err);
    }

    ScriptError::new(console::describe_uncaught(ctx.catch()))
}

fn engine_error(err: Error) -> ScriptError {
    ScriptError::new(format!("engine error: {err}"))
}
