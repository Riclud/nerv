//! `console`, written in Rust: the engine formats values (see `inspect`), the runtime's
//! output prints them.

use std::rc::Rc;

use nerv_engine::{Modules, Output, Stream};
use rquickjs::function::{Opt, Rest};
use rquickjs::module::{Declarations, Exports, ModuleDef};
use rquickjs::{Coerced, Ctx, Exception, Function, JsLifetime, Object, Result, Type, Value};

use crate::inspect::{DEFAULT_DEPTH, inspect};

/// The engine module that exports `inspect`, the console's formatter for scripts that
/// build messages (the test runner).
pub const INSPECT_MODULE: &str = "nerv:internal/inspect";

/// `%o` shows more of an object than `%O` does.
const VERBOSE_DEPTH: usize = 4;

struct InspectUserData {
    modules: Rc<dyn Modules>,
    output: Output,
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
        output: output.clone(),
    })
    .map_err(|_| Exception::throw_internal(ctx, "console was installed twice"))?;

    let console = Object::new(ctx.clone())?;

    for (name, stream) in METHODS {
        let output = output.clone();
        let modules = modules.clone();
        let print = move |args: Rest<Value<'_>>| {
            let mut line = format_args(&args.0, modules.as_ref());

            line.push('\n');
            output(stream, &line);
        };

        console.set(name, Function::new(ctx.clone(), print)?.with_name(name)?)?;
    }

    ctx.globals().set("console", console)
}

pub struct InspectModule;

impl ModuleDef for InspectModule {
    fn declare(declarations: &Declarations) -> Result<()> {
        declarations.declare("inspect")?;
        declarations.declare("format")?;
        declarations.declare("write")?;

        Ok(())
    }

    fn evaluate<'js>(ctx: &Ctx<'js>, exports: &Exports<'js>) -> Result<()> {
        exports.export(
            "inspect",
            Function::new(ctx.clone(), inspect_export)?.with_name("inspect")?,
        )?;
        exports.export(
            "format",
            Function::new(ctx.clone(), format_export)?.with_name("format")?,
        )?;
        exports.export(
            "write",
            Function::new(ctx.clone(), write_export)?.with_name("write")?,
        )?;

        Ok(())
    }
}

/// A value as `console.log` shows it, except that a string is quoted, so it reads as a value.
/// `{ depth }` goes deeper than 2 levels, or without end when it is `null` or `Infinity`.
fn inspect_export<'js>(
    ctx: Ctx<'js>,
    value: Value<'js>,
    options: Opt<Value<'js>>,
) -> Result<String> {
    let data = ctx
        .userdata::<InspectUserData>()
        .ok_or_else(|| Exception::throw_internal(&ctx, "console is not installed"))?;

    let depth = match options.0.as_ref().and_then(Value::as_object) {
        Some(options) => depth_of(options.get("depth")?),
        None => DEFAULT_DEPTH,
    };

    Ok(inspect(&value, depth, data.modules.as_ref()))
}

fn depth_of(depth: Value<'_>) -> usize {
    if depth.is_null() {
        return usize::MAX;
    }

    match depth.as_number() {
        Some(number) if number >= 0.0 => number.min(usize::MAX as f64) as usize,
        _ => DEFAULT_DEPTH,
    }
}

/// Prints text as it is to `"out"` or `"err"`: what `process.stdout.write` needs.
fn write_export(ctx: Ctx<'_>, stream: String, text: String) -> Result<()> {
    let data = ctx
        .userdata::<InspectUserData>()
        .ok_or_else(|| Exception::throw_internal(&ctx, "console is not installed"))?;

    let stream = match stream.as_str() {
        "out" => Stream::Out,
        "err" => Stream::Err,
        _ => {
            return Err(Exception::throw_type(
                &ctx,
                "write goes to \"out\" or \"err\"",
            ));
        }
    };

    (data.output)(stream, &text);

    Ok(())
}

/// What `console.log` would print for these arguments, as a string: Node's `util.format`.
fn format_export<'js>(ctx: Ctx<'js>, args: Rest<Value<'js>>) -> Result<String> {
    let data = ctx
        .userdata::<InspectUserData>()
        .ok_or_else(|| Exception::throw_internal(&ctx, "console is not installed"))?;

    Ok(format_args(&args.0, data.modules.as_ref()))
}

/// How an uncaught exception reads: an error with its stack, anything else marked as thrown.
pub fn describe_uncaught(value: Value<'_>, modules: &dyn Modules) -> String {
    if value.is_error() {
        return inspect(&value, DEFAULT_DEPTH, modules);
    }

    format!("Uncaught {}", format_one(&value, modules))
}

/// One argument of `console.log`: a string as it is, anything else inspected.
fn format_one(value: &Value<'_>, modules: &dyn Modules) -> String {
    if let Some(text) = value.as_string().and_then(|text| text.to_string().ok()) {
        return text;
    }

    inspect(value, DEFAULT_DEPTH, modules)
}

/// What `console.log(...args)` prints. A first string with `%` specifiers takes the
/// arguments after it, as in Node; what is left over follows, separated by spaces.
fn format_args(args: &[Value<'_>], modules: &dyn Modules) -> String {
    let Some((first, rest)) = args.split_first() else {
        return String::new();
    };

    let mut used = 0;
    let mut parts = Vec::new();

    match first.as_string().and_then(|text| text.to_string().ok()) {
        Some(text) if !rest.is_empty() && text.contains('%') => {
            parts.push(substitute(&text, rest, &mut used, modules));
        }
        _ => parts.push(format_one(first, modules)),
    }

    for value in &rest[used..] {
        parts.push(format_one(value, modules));
    }

    parts.join(" ")
}

/// Replaces `%s %d %i %f %j %o %O %c %%` in `text`, taking arguments from `rest` in order. A
/// specifier with no argument left stays as written.
fn substitute(text: &str, rest: &[Value<'_>], used: &mut usize, modules: &dyn Modules) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();

    while let Some(ch) = chars.next() {
        let Some(&spec) = chars.peek().filter(|_| ch == '%') else {
            out.push(ch);
            continue;
        };

        if spec == '%' {
            chars.next();
            out.push('%');
            continue;
        }

        let Some(arg) = rest.get(*used).filter(|_| "sdifjoOc".contains(spec)) else {
            out.push(ch);
            continue;
        };

        chars.next();
        *used += 1;
        out.push_str(&specifier(spec, arg, modules));
    }

    out
}

fn specifier(spec: char, arg: &Value<'_>, modules: &dyn Modules) -> String {
    match spec {
        's' => as_string_spec(arg, modules),
        'd' => numeric_spec(arg, "Number", modules),
        'i' => numeric_spec(arg, "parseInt", modules),
        'f' => numeric_spec(arg, "parseFloat", modules),
        'j' => json_spec(arg),
        'o' => inspect(arg, VERBOSE_DEPTH, modules),
        'O' => inspect(arg, DEFAULT_DEPTH, modules),
        _ => String::new(),
    }
}

/// `%s`: text as it is, objects without a toString of their own inspected shallowly.
fn as_string_spec(arg: &Value<'_>, modules: &dyn Modules) -> String {
    match arg.type_of() {
        Type::String => to_js_string(arg),
        Type::BigInt => format!("{}n", to_js_string(arg)),
        Type::Int | Type::Float => inspect(arg, 0, modules),
        Type::Symbol => inspect(arg, 0, modules),
        Type::Object | Type::Array | Type::Function | Type::Constructor | Type::Exception => {
            match has_own_to_string(arg) {
                true => to_js_string(arg),
                false => inspect(arg, 0, modules),
            }
        }
        _ => to_js_string(arg),
    }
}

/// True when the object's `toString` was written in JS, not the built-in one.
fn has_own_to_string(arg: &Value<'_>) -> bool {
    let Some(object) = arg.as_object() else {
        return false;
    };

    let Ok(method) = object.get::<_, Function>("toString") else {
        return false;
    };

    let Ok(source) = method.get::<_, Function>("toString").and_then(|to_string| {
        to_string.call::<_, String>((rquickjs::function::This(method.clone()),))
    }) else {
        return false;
    };

    !source.contains("[native code]")
}

/// `%d`, `%i` and `%f`: the argument through `Number`, `parseInt` or `parseFloat`.
fn numeric_spec(arg: &Value<'_>, function: &str, modules: &dyn Modules) -> String {
    let ctx = arg.ctx();

    if arg.is_big_int() && function != "parseFloat" {
        return format!("{}n", to_js_string(arg));
    }

    if arg.is_symbol() {
        return "NaN".to_string();
    }

    let converted = ctx
        .globals()
        .get::<_, Function>(function)
        .and_then(|convert| convert.call::<_, Value>((arg.clone(),)));

    match converted {
        Ok(number) => inspect(&number, 0, modules),
        Err(_) => {
            let _ = ctx.catch();

            "NaN".to_string()
        }
    }
}

/// `%j`: JSON, with `[Circular]` where the value contains itself.
fn json_spec(arg: &Value<'_>) -> String {
    match arg.ctx().json_stringify(arg.clone()) {
        Ok(Some(text)) => text.to_string().unwrap_or_default(),
        Ok(None) => "undefined".to_string(),
        Err(_) => {
            let _ = arg.ctx().catch();

            "[Circular]".to_string()
        }
    }
}

fn to_js_string(value: &Value<'_>) -> String {
    value
        .get::<Coerced<String>>()
        .map(|text| text.0)
        .unwrap_or_else(|_| "[unprintable]".to_string())
}
