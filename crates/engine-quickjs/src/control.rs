//! How a script ends early. `exit(code)` stops it at once: it throws an error that no
//! `catch` sees, and the engine refuses to run any more of its code. `onUncaught(handler)`
//! takes the errors that would otherwise end the program, as Node's `uncaughtException` and
//! `unhandledRejection` events do; the test runner uses it to fail one test, not the file.

use std::cell::RefCell;
use std::rc::Rc;

use rquickjs::function::Opt;
use rquickjs::module::{Declarations, Exports, ModuleDef};
use rquickjs::{Ctx, Exception, Function, JsLifetime, Persistent, Result, Value, qjs};

/// The engine module that exports `exit` and `onUncaught`.
pub const MODULE: &str = "nerv:internal/control";

#[derive(Default)]
pub struct Control {
    exit_code: Option<i32>,
    handler: Option<Persistent<Function<'static>>>,
}

pub type SharedControl = Rc<RefCell<Control>>;

impl Control {
    pub fn clear(&mut self) {
        self.handler = None;
    }

    pub fn exit_code(&self) -> Option<i32> {
        self.exit_code
    }

    pub fn handler(&self) -> Option<Persistent<Function<'static>>> {
        self.handler.clone()
    }
}

/// Where an uncaught error came from; the handler gets it as its second argument.
#[derive(Debug, Clone, Copy)]
pub enum Origin {
    Exception,
    Rejection,
}

impl Origin {
    pub fn name(self) -> &'static str {
        match self {
            Self::Exception => "exception",
            Self::Rejection => "rejection",
        }
    }
}

struct ControlUserData {
    control: SharedControl,
}

unsafe impl<'js> JsLifetime<'js> for ControlUserData {
    type Changed<'to> = ControlUserData;
}

pub fn install(ctx: &Ctx<'_>, control: SharedControl) -> Result<()> {
    ctx.store_userdata(ControlUserData { control })
        .map(|_| ())
        .map_err(|_| Exception::throw_internal(ctx, "control was installed twice"))
}

pub struct ControlModule;

impl ModuleDef for ControlModule {
    fn declare(declarations: &Declarations) -> Result<()> {
        declarations.declare("exit")?;
        declarations.declare("onUncaught")?;

        Ok(())
    }

    fn evaluate<'js>(ctx: &Ctx<'js>, exports: &Exports<'js>) -> Result<()> {
        exports.export("exit", Function::new(ctx.clone(), exit)?.with_name("exit")?)?;
        exports.export(
            "onUncaught",
            Function::new(ctx.clone(), on_uncaught)?.with_name("onUncaught")?,
        )?;

        Ok(())
    }
}

fn control(ctx: &Ctx<'_>) -> Result<SharedControl> {
    let data = ctx
        .userdata::<ControlUserData>()
        .ok_or_else(|| Exception::throw_internal(ctx, "control is not installed"))?;

    Ok(data.control.clone())
}

fn exit<'js>(ctx: Ctx<'js>, code: i32) -> Result<()> {
    let control = control(&ctx)?;

    control.borrow_mut().exit_code = Some(code);

    let error = Exception::from_message(ctx.clone(), "the script called exit")?.into_value();

    // SAFETY: the value is a live Error object of this context; only a flag on it is set.
    unsafe { qjs::JS_SetUncatchableError(ctx.as_raw().as_ptr(), error.as_raw()) };

    Err(ctx.throw(error))
}

/// Sets the handler, or takes it away when called without a function.
fn on_uncaught<'js>(ctx: Ctx<'js>, handler: Opt<Value<'js>>) -> Result<()> {
    let handler = match handler.0 {
        Some(value) if !value.is_undefined() => {
            let Some(function) = value.into_function() else {
                return Err(Exception::throw_type(&ctx, "onUncaught takes a function"));
            };

            Some(Persistent::save(&ctx, function))
        }
        _ => None,
    };

    control(&ctx)?.borrow_mut().handler = handler;

    Ok(())
}
