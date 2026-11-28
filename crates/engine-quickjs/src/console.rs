//! `console`, written in Rust: the engine formats values, the runtime's output prints them.

use std::rc::Rc;

use nerv_engine::{Modules, Output, Stream};
use rquickjs::function::Rest;
use rquickjs::module::{Declarations, Exports, ModuleDef};
use rquickjs::{Coerced, Ctx, Exception, Function, JsLifetime, Object, Result, Type, Value};

/// The engine module that exports `inspect`, the console's formatter for scripts that
/// build messages (the test runner).
pub const INSPECT_MODULE: &str = "nerv:internal/inspect";

struct InspectUserData {
    modules: Rc<dyn Modules>,
}

unsafe impl<'js> JsLifetime<'js> for InspectUserData {
    type Changed<'to> = InspectUserData;
}

const METHODS: [(&str, Stream); 5] = [
    ("log", Stream::Out),
    ("info", Stream::Out),
    ("debug", Stream::Out),
    ("warn", Stream::Err),
    ("error", Stream::Err),
];

pub fn install(ctx: &Ctx<'_>, output: Output, modules: Rc<dyn Modules>) -> Result<()> {
    ctx.store_userdata(InspectUserData {
        modules: modules.clone(),
    })
    .map_err(|_| Exception::throw_internal(ctx, "console was installed twice"))?;

    let console = Object::new(ctx.clone())?;

    for (name, stream) in METHODS {
        let output = output.clone();
        let modules = modules.clone();
        let print = move |args: Rest<Value<'_>>| {
            output(stream, &format_args(&args.0, modules.as_ref()));
        };

        console.set(name, Function::new(ctx.clone(), print)?.with_name(name)?)?;
    }

    ctx.globals().set("console", console)
}

pub struct InspectModule;

impl ModuleDef for InspectModule {
    fn declare(declarations: &Declarations) -> Result<()> {
        declarations.declare("inspect")?;

        Ok(())
    }

    fn evaluate<'js>(ctx: &Ctx<'js>, exports: &Exports<'js>) -> Result<()> {
        exports.export(
            "inspect",
            Function::new(ctx.clone(), inspect)?.with_name("inspect")?,
        )?;

        Ok(())
    }
}

/// A value as `console.log` shows it, except that a string is quoted, so it reads as a value.
fn inspect<'js>(ctx: Ctx<'js>, value: Value<'js>) -> Result<String> {
    let data = ctx
        .userdata::<InspectUserData>()
        .ok_or_else(|| Exception::throw_internal(&ctx, "console is not installed"))?;

    if value.is_string() {
        return Ok(format_object(&value));
    }

    Ok(format_value(&value, data.modules.as_ref()))
}

/// How an uncaught exception reads: an error with its stack, anything else marked as thrown.
pub fn describe_uncaught(value: Value<'_>, modules: &dyn Modules) -> String {
    if value.is_error() {
        return format_value(&value, modules);
    }

    format!("Uncaught {}", format_value(&value, modules))
}

fn format_args(args: &[Value<'_>], modules: &dyn Modules) -> String {
    let parts: Vec<String> = args
        .iter()
        .map(|value| format_value(value, modules))
        .collect();

    parts.join(" ")
}

fn format_value(value: &Value<'_>, modules: &dyn Modules) -> String {
    if let Some(object) = value.as_object().filter(|_| value.is_error()) {
        return format_error(object, modules);
    }

    match value.type_of() {
        Type::Object | Type::Array => format_object(value),
        Type::Function | Type::Constructor => "[Function]".to_string(),
        Type::Symbol => "Symbol()".to_string(),
        // ToString turns -0 into "0"; console shows the sign, as Node does.
        Type::Float
            if value
                .as_float()
                .is_some_and(|n| n == 0.0 && n.is_sign_negative()) =>
        {
            "-0".to_string()
        }
        _ => to_js_string(value),
    }
}

// A first, plain rendering; a real inspector (depth, cycles, Map and Set) comes later.
fn format_object(value: &Value<'_>) -> String {
    let json = value.ctx().json_stringify(value.clone()).ok().flatten();

    json.and_then(|text| text.to_string().ok())
        .unwrap_or_else(|| to_js_string(value))
}

// QuickJS keeps only the frames in `stack`; the name and message go on the first line.
fn format_error(error: &Object<'_>, modules: &dyn Modules) -> String {
    let name: String = error.get("name").unwrap_or_else(|_| "Error".to_string());
    let message: String = error.get("message").unwrap_or_default();
    let stack: String = error.get("stack").unwrap_or_default();
    let head = if message.is_empty() {
        name
    } else {
        format!("{name}: {message}")
    };

    if stack.is_empty() {
        return head;
    }

    format!("{head}\n{}", crate::stack::remap(stack.trim_end(), modules))
}

fn to_js_string(value: &Value<'_>) -> String {
    value
        .get::<Coerced<String>>()
        .map(|text| text.0)
        .unwrap_or_else(|_| "[unprintable]".to_string())
}
