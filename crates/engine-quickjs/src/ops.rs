//! `op(name, ...args)`: the one door from JS into the runtime. It returns a promise and
//! remembers how to settle it; the runtime does the work elsewhere and answers later.
//! `opSync(name, ...args)` is the same door for calls that are instant: it returns the
//! value, or throws the same kind of error a rejected op carries. `cancellableOp(name, ...args)`
//! starts an op like `op` and returns `{ promise, cancel }`: `cancel()` makes the runtime drop
//! the work and leaves the promise pending for good, so the caller settles whatever waits on
//! it. The op id stays inside; JS only ever holds the function that can cancel that one op.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use nerv_engine::{Completion, OpCall, OpError, Scheduler, SyncOps};
use rquickjs::function::Rest;
use rquickjs::module::{Declarations, Exports, ModuleDef};
use rquickjs::{
    Array, Atom, Ctx, Error, Exception, Function, Object, Persistent, Promise, Result, TypedArray,
    Value,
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
    sync_ops: Rc<dyn SyncOps>,
}

unsafe impl<'js> rquickjs::JsLifetime<'js> for OpsUserData {
    type Changed<'to> = OpsUserData;
}

pub fn install(
    ctx: &Ctx<'_>,
    ops: SharedOps,
    scheduler: Rc<dyn Scheduler>,
    sync_ops: Rc<dyn SyncOps>,
) -> Result<()> {
    ctx.store_userdata(OpsUserData {
        ops,
        scheduler,
        sync_ops,
    })
    .map(|_| ())
    .map_err(|_| Error::new_loading_message(MODULE, "ops were installed twice"))
}

pub struct OpsModule;

impl ModuleDef for OpsModule {
    fn declare(declarations: &Declarations) -> Result<()> {
        declarations.declare("op")?;
        declarations.declare("cancellableOp")?;
        declarations.declare("opSync")?;

        Ok(())
    }

    fn evaluate<'js>(ctx: &Ctx<'js>, exports: &Exports<'js>) -> Result<()> {
        exports.export("op", Function::new(ctx.clone(), call_op)?.with_name("op")?)?;
        exports.export(
            "cancellableOp",
            Function::new(ctx.clone(), call_cancellable)?.with_name("cancellableOp")?,
        )?;
        exports.export(
            "opSync",
            Function::new(ctx.clone(), call_sync)?.with_name("opSync")?,
        )?;

        Ok(())
    }
}

fn call_op<'js>(ctx: Ctx<'js>, args: Rest<Value<'js>>) -> Result<Promise<'js>> {
    start_op(&ctx, args.0).map(|(promise, _)| promise)
}

fn call_cancellable<'js>(ctx: Ctx<'js>, args: Rest<Value<'js>>) -> Result<Object<'js>> {
    let (promise, id) = start_op(&ctx, args.0)?;
    let cancel = move |ctx: Ctx<'_>| cancel_op(&ctx, id);
    let started = Object::new(ctx.clone())?;

    started.set("promise", promise)?;
    started.set(
        "cancel",
        Function::new(ctx.clone(), cancel)?.with_name("cancel")?,
    )?;

    Ok(started)
}

fn start_op<'js>(ctx: &Ctx<'js>, args: Vec<Value<'js>>) -> Result<(Promise<'js>, u64)> {
    let mut args = args.into_iter();

    let Some(name) = args.next().and_then(|name| name.as_string().cloned()) else {
        return Err(Exception::throw_type(ctx, "op needs a name"));
    };

    let name = name.to_string()?;
    let args = args
        .map(|arg| to_op_value(ctx, arg, 0))
        .collect::<Result<Vec<_>>>()?;
    let (promise, resolve, reject) = Promise::new(ctx)?;

    let data = ctx
        .userdata::<OpsUserData>()
        .ok_or_else(|| Exception::throw_internal(ctx, "ops are not installed"))?;

    let id = {
        let mut ops = data.ops.borrow_mut();

        ops.next_id += 1;

        let id = ops.next_id;
        let pending = Pending {
            resolve: Persistent::save(ctx, resolve),
            reject: Persistent::save(ctx, reject),
        };

        ops.pending.insert(id, pending);

        id
    };

    data.scheduler.start_op(OpCall { id, name, args });

    Ok((promise, id))
}

/// Forgets how to settle the promise and tells the runtime to drop the work. Nothing
/// happens when the op already finished.
fn cancel_op(ctx: &Ctx<'_>, id: u64) -> Result<()> {
    let data = ctx
        .userdata::<OpsUserData>()
        .ok_or_else(|| Exception::throw_internal(ctx, "ops are not installed"))?;

    let pending = data.ops.borrow_mut().pending.remove(&id);

    if pending.is_some() {
        data.scheduler.cancel_op(id);
    }

    Ok(())
}

fn call_sync<'js>(ctx: Ctx<'js>, args: Rest<Value<'js>>) -> Result<Value<'js>> {
    let mut args = args.0.into_iter();

    let Some(name) = args.next().and_then(|name| name.as_string().cloned()) else {
        return Err(Exception::throw_type(&ctx, "opSync needs a name"));
    };

    let name = name.to_string()?;

    // The render path reads the app's nodes where they already live:
    // converting them into op values would cost more than the work itself.
    if name == "ui.render" || name == "ui.renderBuffer" {
        let message = if name == "ui.render" {
            "ui.render needs a label and the nodes"
        } else {
            "ui.renderBuffer needs a label and the nodes"
        };
        let mut raw = args.into_iter();

        let Some(label) = raw
            .next()
            .and_then(|label| label.as_string().and_then(|text| text.to_string().ok()))
        else {
            return Err(Exception::throw_type(&ctx, message));
        };

        let Some(nodes) = raw.next() else {
            return Err(Exception::throw_type(&ctx, message));
        };

        let answer = if name == "ui.render" {
            crate::render::render(&ctx, &label, &nodes)
        } else {
            crate::render::render_buffer(&ctx, &label, &nodes)
        };

        let Some((kind, text)) = answer else {
            return Ok(Value::new_null(ctx));
        };

        let out = rquickjs::Object::new(ctx.clone())?;

        out.set("kind", kind)?;
        out.set("text", text)?;

        return Ok(out.into_value());
    }

    // The ui diff reads both trees where they already live: converting them
    // into op values would cost more than the diff itself.
    if name == "ui.diffRaw" {
        let mut raw = args.into_iter();

        let Some(previous) = raw.next() else {
            return Err(Exception::throw_type(&ctx, "ui.diffRaw needs two trees"));
        };

        let Some(next) = raw.next() else {
            return Err(Exception::throw_type(&ctx, "ui.diffRaw needs two trees"));
        };

        return match crate::ui::diff_raw(&ctx, &previous, &next) {
            Some(text) => rquickjs::String::from_str(ctx, &text).map(|text| text.into_value()),
            None => Ok(Value::new_null(ctx)),
        };
    }

    let args = args
        .map(|arg| to_op_value(&ctx, arg, 0))
        .collect::<Result<Vec<_>>>()?;

    let data = ctx
        .userdata::<OpsUserData>()
        .ok_or_else(|| Exception::throw_internal(&ctx, "ops are not installed"))?;

    match data.sync_ops.call_sync(&name, args) {
        Ok(value) => from_op_value(&ctx, value),
        Err(error) => Err(ctx.throw(op_error(&ctx, error)?)),
    }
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

/// Arrays and objects nest only this deep, which also stops a value that contains itself.
const MAX_DEPTH: usize = 64;

const UNSUPPORTED: &str = "op arguments are undefined, null, booleans, numbers, strings, \
    Uint8Arrays, arrays and plain objects";

fn to_op_value<'js>(ctx: &Ctx<'js>, value: Value<'js>, depth: usize) -> Result<nerv_engine::Value> {
    let constructor: Object = ctx.globals().get("Object")?;
    let standard: Object = constructor.get("prototype")?;

    convert(ctx, value, depth, &standard)
}

fn convert<'js>(
    ctx: &Ctx<'js>,
    value: Value<'js>,
    depth: usize,
    standard: &Object<'js>,
) -> Result<nerv_engine::Value> {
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

    if let Ok(bytes) = TypedArray::<u8>::from_value(value.clone()) {
        // SAFETY: the bytes are copied out at once, and no JS runs while the slice lives.
        let copied = unsafe { bytes.as_bytes() }.unwrap_or_default().to_vec();

        return Ok(nerv_engine::Value::Bytes(copied));
    }

    if depth >= MAX_DEPTH {
        return Err(Exception::throw_type(
            ctx,
            "op arguments are nested too deep",
        ));
    }

    if let Some(array) = value.as_array() {
        let items = array
            .iter::<Value>()
            .map(|item| convert(ctx, item?, depth + 1, standard))
            .collect::<Result<Vec<_>>>()?;

        return Ok(nerv_engine::Value::Array(items));
    }

    if let Some(object) = value.as_object()
        && is_plain(object, standard)?
    {
        let entries = object
            .props::<String, Value>()
            .map(|entry| {
                let (key, item) = entry?;

                Ok((key, convert(ctx, item, depth + 1, standard)?))
            })
            .collect::<Result<Vec<_>>>()?;

        return Ok(nerv_engine::Value::Object(entries));
    }

    Err(Exception::throw_type(ctx, UNSUPPORTED))
}

/// A plain object has `Object.prototype` or nothing above it; functions, Maps and class
/// instances do not.
fn is_plain<'js>(object: &Object<'js>, standard: &Object<'js>) -> Result<bool> {
    let Some(prototype) = object.get_prototype() else {
        return Ok(true);
    };

    Ok(&prototype == standard)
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
        Op::Array(items) => {
            let array = Array::new(ctx.clone())?;

            for (index, item) in items.into_iter().enumerate() {
                array.set(index, from_op_value(ctx, item)?)?;
            }

            array.into_value()
        }
        Op::Object(entries) => {
            let object = Object::new(ctx.clone())?;

            for (key, item) in entries {
                object.set(key, from_op_value(ctx, item)?)?;
            }

            object.into_value()
        }
        Op::Records { keys, rows } => records(ctx, &keys, rows)?,
    };

    Ok(value)
}

/// Rows as objects, with each key made into an atom once instead of once a row.
fn records<'js>(
    ctx: &Ctx<'js>,
    keys: &[String],
    rows: Vec<Vec<nerv_engine::Value>>,
) -> Result<Value<'js>> {
    let atoms = keys
        .iter()
        .map(|key| Atom::from_str(ctx.clone(), key))
        .collect::<Result<Vec<_>>>()?;
    let array = Array::new(ctx.clone())?;

    for (index, row) in rows.into_iter().enumerate() {
        let object = Object::new(ctx.clone())?;

        for (atom, item) in atoms.iter().zip(row) {
            object.set(atom.clone(), from_op_value(ctx, item)?)?;
        }

        array.set(index, object)?;
    }

    Ok(array.into_value())
}

fn op_error<'js>(ctx: &Ctx<'js>, error: OpError) -> Result<Value<'js>> {
    let constructor: Function = ctx.globals().get("Error")?;
    let object: Object = constructor.call((error.message,))?;

    if let Some(code) = error.code {
        object.set("code", code)?;
    }

    Ok(object.into_value())
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::time::Duration;

    use nerv_engine::{
        Completion, Engine, Modules, OpCall, OpError, Scheduler, Stream, SyncOps, Value,
    };

    use crate::{Embedding, QuickJs};

    const SCRIPT: &str = r#"
        import { op, opSync } from "nerv:internal/ops";

        op("in", {
          b: 1,
          a: [true, null, "s", new Uint8Array([1, 2]), undefined],
          nested: { deep: [[]] },
          bare: Object.create(null),
        });
        op("out").then((value) => console.log(JSON.stringify(value), value.list instanceof Array));

        console.log(JSON.stringify(opSync("echo", [1, "two"], new Uint8Array([3]))));

        try {
          opSync("fail");
        } catch (error) {
          console.log(error instanceof Error, error.code, error.message);
        }

        const refused = [() => {}, new Map(), new (class A {})(), new Date(), Symbol("s")];
        const cycle = {};

        cycle.self = cycle;
        refused.push(cycle);

        for (const value of refused) {
          try {
            op("refused", value);
          } catch (error) {
            console.log(error.name);
          }
        }
    "#;

    struct Echo;

    impl SyncOps for Echo {
        fn call_sync(&self, name: &str, args: Vec<Value>) -> Result<Value, OpError> {
            match name {
                "echo" => Ok(Value::Array(args)),
                _ => Err(OpError::new("ENOSYS", "no such sync op")),
            }
        }
    }

    struct Script;

    impl Modules for Script {
        fn resolve(&self, _base: &str, specifier: &str) -> Result<String, String> {
            Ok(specifier.to_string())
        }

        fn load(&self, _name: &str) -> Result<String, String> {
            Ok(SCRIPT.to_string())
        }

        fn original_position(&self, _name: &str, _line: u32, _column: u32) -> Option<(u32, u32)> {
            None
        }
    }

    #[derive(Default)]
    struct Recorder(RefCell<Vec<OpCall>>);

    impl Scheduler for Recorder {
        fn set_timer(&self, _id: u64, _delay: Duration, _repeat: bool) {}

        fn clear_timer(&self, _id: u64) {}

        fn unref_timer(&self, _id: u64) {}

        fn start_op(&self, call: OpCall) {
            self.0.borrow_mut().push(call);
        }

        fn cancel_op(&self, _id: u64) {}
    }

    #[test]
    fn arrays_and_plain_objects_cross_both_ways() {
        let lines = Rc::new(RefCell::new(Vec::new()));
        let recorder = Rc::new(Recorder::default());
        let sink = lines.clone();
        let mut engine = QuickJs::new(Embedding {
            output: Rc::new(move |stream, text| {
                assert_eq!(stream, Stream::Out);
                sink.borrow_mut()
                    .push(text.trim_end_matches('\n').to_string());
            }),
            modules: Rc::new(Script),
            scheduler: recorder.clone(),
            sync_ops: Rc::new(Echo),
            interrupt: None,
        })
        .expect("the engine starts");

        engine.run_main("main").expect("the script runs");

        let calls = recorder.0.borrow().clone();

        assert_eq!(calls.len(), 2);
        assert_eq!(
            calls[0].args,
            [Value::Object(vec![
                ("b".into(), Value::Number(1.0)),
                (
                    "a".into(),
                    Value::Array(vec![
                        Value::Bool(true),
                        Value::Null,
                        Value::String("s".into()),
                        Value::Bytes(vec![1, 2]),
                        Value::Undefined,
                    ])
                ),
                (
                    "nested".into(),
                    Value::Object(vec![(
                        "deep".into(),
                        Value::Array(vec![Value::Array(vec![])])
                    )])
                ),
                ("bare".into(), Value::Object(vec![])),
            ])]
        );

        let reply = Value::Object(vec![
            ("z".into(), Value::Number(1.0)),
            (
                "list".into(),
                Value::Array(vec![Value::String("x".into()), Value::Null]),
            ),
            ("a".into(), Value::Object(vec![])),
        ]);

        engine
            .complete_ops(vec![Completion {
                id: calls[1].id,
                result: Ok(reply),
            }])
            .expect("the reply settles");

        assert_eq!(
            *lines.borrow(),
            [
                r#"[[1,"two"],{"0":3}]"#.to_string(),
                "true ENOSYS no such sync op".to_string()
            ]
            .into_iter()
            .chain(["TypeError"; 6].map(String::from))
            .chain([r#"{"z":1,"list":["x",null],"a":{}} true"#.to_string()])
            .collect::<Vec<_>>()
        );
    }
}
