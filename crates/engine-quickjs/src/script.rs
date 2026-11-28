//! What CommonJS needs from the engine. `evalScript(code, filename)` runs code as a classic
//! script and gives its value: a required file is wrapped in a function, with its own name
//! in the stack. `importSync(name)` gives the namespace of a module at once, loading and
//! running it when no import did yet: `require` of an ES module, Node's modules among them.

use std::cell::Cell;
use std::ffi::CString;
use std::rc::Rc;

use nerv_engine::Modules;
use rquickjs::context::EvalOptions;
use rquickjs::module::{Declarations, Exports, ModuleDef};
use rquickjs::promise::PromiseState;
use rquickjs::{Ctx, Exception, Function, JsLifetime, Object, Result, Value, qjs};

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

pub struct ScriptUserData {
    modules: Rc<dyn Modules>,
}

unsafe impl<'js> JsLifetime<'js> for ScriptUserData {
    type Changed<'to> = ScriptUserData;
}

pub fn install(ctx: &Ctx<'_>, modules: Rc<dyn Modules>) -> Result<()> {
    ctx.store_userdata(ScriptUserData { modules })
        .map(|_| ())
        .map_err(|_| Exception::throw_internal(ctx, "the script module was installed twice"))
}

// Small code parses faster than its bytecode is read and checked; only big files are kept.
const KEEP_FROM: usize = 64 * 1024;

/// Runs `code` as a classic script. Big code is compiled once and its bytecode kept by the
/// runtime, so the next run reads it instead of parsing the text again.
fn eval_script<'js>(ctx: Ctx<'js>, code: String, filename: String) -> Result<Value<'js>> {
    let modules = ctx
        .userdata::<ScriptUserData>()
        .map(|data| data.modules.clone());

    let (Some(modules), true) = (modules, code.len() >= KEEP_FROM) else {
        return eval_text(&ctx, code, filename);
    };

    if let Some(bytecode) = modules.bytecode(&filename, &code)
        && let Some(function) = read_bytecode(&ctx, &bytecode)
    {
        return run_compiled(&ctx, function);
    }

    let Ok(source) = CString::new(code.as_bytes()) else {
        // A NUL inside the code cannot go through the C call; the plain way takes it.
        return eval_text(&ctx, code, filename);
    };

    let name = CString::new(filename.as_bytes()).unwrap_or_default();
    let flags = (qjs::JS_EVAL_TYPE_GLOBAL | qjs::JS_EVAL_FLAG_COMPILE_ONLY) as i32;

    // SAFETY: the source is NUL-terminated and outlives the call; the value is owned.
    let function = unsafe {
        qjs::JS_Eval(
            ctx.as_raw().as_ptr(),
            source.as_ptr(),
            code.len() as _,
            name.as_ptr(),
            flags,
        )
    };

    if is_exception(function) {
        return Err(rquickjs::Error::Exception);
    }

    if let Some(bytecode) = write_bytecode(&ctx, function) {
        modules.keep_bytecode(&filename, &code, &bytecode);
    }

    run_compiled(&ctx, function)
}

fn eval_text<'js>(ctx: &Ctx<'js>, code: String, filename: String) -> Result<Value<'js>> {
    let mut options = EvalOptions::default();

    options.global = true;
    options.strict = false;
    options.filename = Some(filename);

    ctx.eval_with_options(code, options)
}

fn is_exception(value: qjs::JSValue) -> bool {
    // SAFETY: reading the tag of a value touches nothing else.
    unsafe { qjs::JS_VALUE_GET_NORM_TAG(value) == qjs::JS_TAG_EXCEPTION }
}

/// A compiled function from kept bytecode, or `None` when this build cannot read it.
fn read_bytecode(ctx: &Ctx<'_>, bytecode: &[u8]) -> Option<qjs::JSValue> {
    // SAFETY: QuickJS copies what it needs out of the buffer, which lives through the call.
    let function = unsafe {
        qjs::JS_ReadObject(
            ctx.as_raw().as_ptr(),
            bytecode.as_ptr(),
            bytecode.len() as _,
            qjs::JS_READ_OBJ_BYTECODE as i32,
        )
    };

    if !is_exception(function) {
        return Some(function);
    }

    // Bytecode of another QuickJS, or a damaged file: the error is dropped and the text parsed.
    let _ = ctx.catch();

    None
}

// The source stays in, though it makes the bytecode several times bigger: without it a
// function's toString would say [native code] from the second run on.
fn write_bytecode(ctx: &Ctx<'_>, function: qjs::JSValue) -> Option<Vec<u8>> {
    let mut size = 0;

    // SAFETY: the function is a live compiled value; the buffer is copied and then freed.
    unsafe {
        let buffer = qjs::JS_WriteObject(
            ctx.as_raw().as_ptr(),
            &mut size,
            function,
            qjs::JS_WRITE_OBJ_BYTECODE as i32,
        );

        if buffer.is_null() {
            let _ = ctx.catch();

            return None;
        }

        let bytes = std::slice::from_raw_parts(buffer, size as usize).to_vec();

        qjs::js_free(ctx.as_raw().as_ptr(), buffer.cast());

        Some(bytes)
    }
}

fn run_compiled<'js>(ctx: &Ctx<'js>, function: qjs::JSValue) -> Result<Value<'js>> {
    // SAFETY: JS_EvalFunction takes the function, and its result is an owned value.
    let result = unsafe { qjs::JS_EvalFunction(ctx.as_raw().as_ptr(), function) };

    if is_exception(result) {
        return Err(rquickjs::Error::Exception);
    }

    // SAFETY: the value is owned, from this context.
    Ok(unsafe { Value::from_raw(ctx.clone(), result) })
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
