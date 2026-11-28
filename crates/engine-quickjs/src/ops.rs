//! `op(name, ...args)`: the one door from JS into the runtime. It returns a promise and
//! remembers how to settle it; the runtime does the work elsewhere and answers later.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use nerv_engine::{Completion, OpCall, OpError, Scheduler};
use rquickjs::function::Rest;
use rquickjs::module::{Declarations, Exports, ModuleDef};
use rquickjs::{
    Ctx, Error, Exception, Function, Object, Persistent, Promise, Result, TypedArray, Value,
};

/// The built-in module that exports `op`; the runtime's own modules import it.
pub const MODULE: &str = "nerv:internal/ops";

struct Pending {
    resolve: Persistent<Function<'static>>,
    reject: Persistent<Function<'static>>,
}

#[derive(Default)]
pub struct Ops {
    next_id: u64,
    pending: HashMap<u64, Pending>,
}

pub type SharedOps = Rc<RefCell<Ops>>;

impl Ops {
    pub fn clear(&mut self) {
        self.pending.clear();
    }
}

/// What `op` needs, kept in the context so the module definition can reach it.
pub struct OpsUserData {
    ops: SharedOps,
    scheduler: Rc<dyn Scheduler>,
}

unsafe impl<'js> rquickjs::JsLifetime<'js> for OpsUserData {
    type Changed<'to> = OpsUserData;
}

pub fn install(ctx: &Ctx<'_>, ops: SharedOps, scheduler: Rc<dyn Scheduler>) -> Result<()> {
    ctx.store_userdata(OpsUserData { ops, scheduler })
        .map(|_| ())
        .map_err(|_| Error::new_loading_message(MODULE, "ops were installed twice"))
}

pub struct OpsModule;

impl ModuleDef for OpsModule {
    fn declare(declarations: &Declarations) -> Result<()> {
        declarations.declare("op")?;

        Ok(())
    }

    fn evaluate<'js>(ctx: &Ctx<'js>, exports: &Exports<'js>) -> Result<()> {
        exports.export("op", Function::new(ctx.clone(), call_op)?.with_name("op")?)?;

        Ok(())
    }
}

fn call_op<'js>(ctx: Ctx<'js>, args: Rest<Value<'js>>) -> Result<Promise<'js>> {
    let mut args = args.0.into_iter();

    let Some(name) = args.next().and_then(|name| name.as_string().cloned()) else {
        return Err(Exception::throw_type(&ctx, "op needs a name"));
    };

    let name = name.to_string()?;
    let args = args
        .map(|arg| to_op_value(&ctx, arg))
        .collect::<Result<Vec<_>>>()?;
    let (promise, resolve, reject) = Promise::new(&ctx)?;

    let data = ctx
        .userdata::<OpsUserData>()
        .ok_or_else(|| Exception::throw_internal(&ctx, "ops are not installed"))?;

    let id = {
        let mut ops = data.ops.borrow_mut();

        ops.next_id += 1;

        let id = ops.next_id;
        let pending = Pending {
            resolve: Persistent::save(&ctx, resolve),
            reject: Persistent::save(&ctx, reject),
        };

        ops.pending.insert(id, pending);

        id
    };

    data.scheduler.start_op(OpCall { id, name, args });

    Ok(promise)
}

/// Settles the promise of every completion; called inside one engine turn.
pub fn settle(ctx: &Ctx<'_>, ops: &SharedOps, completions: Vec<Completion>) -> Result<()> {
    for completion in completions {
        let Some(pending) = ops.borrow_mut().pending.remove(&completion.id) else {
            continue;
        };

        match completion.result {
            Ok(value) => {
                let resolve = pending.resolve.restore(ctx)?;

                resolve.call::<_, ()>((from_op_value(ctx, value)?,))?;
            }
            Err(error) => {
                let reject = pending.reject.restore(ctx)?;

                reject.call::<_, ()>((op_error(ctx, error)?,))?;
            }
        }
    }

    Ok(())
}

fn to_op_value<'js>(ctx: &Ctx<'js>, value: Value<'js>) -> Result<nerv_engine::Value> {
    if value.is_undefined() {
        return Ok(nerv_engine::Value::Undefined);
    }

    if value.is_null() {
        return Ok(nerv_engine::Value::Null);
    }

    if let Some(flag) = value.as_bool() {
        return Ok(nerv_engine::Value::Bool(flag));
    }

    if let Some(number) = value.as_number() {
        return Ok(nerv_engine::Value::Number(number));
    }

    if let Some(text) = value.as_string() {
        return Ok(nerv_engine::Value::String(text.to_string()?));
    }

    if let Ok(bytes) = TypedArray::<u8>::from_value(value) {
        // SAFETY: the bytes are copied out at once, and no JS runs while the slice lives.
        let copied = unsafe { bytes.as_bytes() }.unwrap_or_default().to_vec();

        return Ok(nerv_engine::Value::Bytes(copied));
    }

    Err(Exception::throw_type(
        ctx,
        "op arguments are undefined, null, booleans, numbers, strings or Uint8Arrays",
    ))
}

fn from_op_value<'js>(ctx: &Ctx<'js>, value: nerv_engine::Value) -> Result<Value<'js>> {
    use nerv_engine::Value as Op;

    let value = match value {
        Op::Undefined => Value::new_undefined(ctx.clone()),
        Op::Null => Value::new_null(ctx.clone()),
        Op::Bool(flag) => Value::new_bool(ctx.clone(), flag),
        Op::Number(number) => Value::new_number(ctx.clone(), number),
        Op::String(text) => rquickjs::String::from_str(ctx.clone(), &text)?.into_value(),
        Op::Bytes(bytes) => TypedArray::<u8>::new(ctx.clone(), bytes)?.into_value(),
    };

    Ok(value)
}

fn op_error<'js>(ctx: &Ctx<'js>, error: OpError) -> Result<Value<'js>> {
    let constructor: Function = ctx.globals().get("Error")?;
    let object: Object = constructor.call((error.message,))?;

    if let Some(code) = error.code {
        object.set("code", code)?;
    }

    Ok(object.into_value())
}
