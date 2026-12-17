//! A Node-like `util.inspect` for `console`: strings quoted when nested, `{ a: 1 }`, `[ 1, 2 ]`,
//! `Map(1) { 'a' => 1 }`, cycles, classes, depth and line breaking, written in Rust over the
//! engine's objects. The few reflection calls it needs (property descriptors, `Array.from`,
//! `Object.prototype.toString`) go through the JS built-ins.
//!
//! Line breaking follows Node's rule with `breakLength` 80 and `compact` 3: the entries of an
//! object share one line when the entries, their separators and the opening brace (plus 10)
//! add up to at most 80, none of them has a line break, and the object holds at most two
//! more levels of objects; otherwise every entry gets its own line, indented by 2. An array
//! of more than six short entries is first laid out in aligned columns. This matches Node 26
//! on `tests/js/console.js`. Not done: splitting long strings over lines, `showHidden` (so
//! `%o` is only deeper), `Symbol.toStringTag` and Proxy details. An object may take over its own text with a
//! method under `Symbol.for("nodejs.util.inspect.custom")`, as in Node: it gets the depth left
//! and an empty options object, and a string it returns is used as it is.

use nerv_engine::Modules;
use rquickjs::function::This;
use rquickjs::object::Filter;
use rquickjs::promise::PromiseState;
use rquickjs::{ArrayBuffer, Coerced, Ctx, Function, Object, Result, Symbol, Type, Value};

/// How deep nested objects are shown; below it they read `[Object]` or `[Array]`.
pub const DEFAULT_DEPTH: usize = 2;

/// Arrays, Sets, Maps and typed arrays show this many entries, then `... N more items`.
const MAX_ENTRIES: usize = 100;

/// Node's `breakLength`: a single-line form must fit this width.
const BREAK_LENGTH: usize = 80;

/// Node's `compact` setting: up to this many levels of nesting may share one line.
const COMPACT: usize = 3;

/// The deepest nesting shown, whatever depth the caller asks for: `depth: null`
/// must not turn into an unbounded Rust recursion.
const MAX_DEPTH: usize = 64;

/// A run of holes longer than this is one marker: checking every index of
/// `new Array(2**32 - 1)` would take minutes.
const MAX_HOLES: usize = 1000;

const ARRAY_GROUPING_FROM: usize = 7;

/// The text of `value` as `console.log` shows it inside another value: strings are quoted.
pub fn inspect<'js>(value: &Value<'js>, depth: usize, modules: &dyn Modules) -> String {
    let ctx = value.ctx().clone();

    let shown = Inspector::new(ctx.clone(), depth, modules)
        .and_then(|mut inspector| inspector.value(value, 0));

    shown.unwrap_or_else(|_| {
        // A getter or a Proxy trap threw; the exception is not the caller's business.
        let _ = ctx.catch();

        "[unprintable]".to_string()
    })
}

/// The built-ins the inspector calls, read from the globals when an inspection starts. A
/// script that deleted one gets `[unprintable]` from `console.log`.
struct Tools<'js> {
    tag: Function<'js>,
    descriptor: Function<'js>,
    has_own: Function<'js>,
    array_from: Function<'js>,
    source: Function<'js>,
    string: Function<'js>,
    custom: Symbol<'js>,
}

impl<'js> Tools<'js> {
    fn new(ctx: &Ctx<'js>) -> Result<Self> {
        let globals = ctx.globals();
        let object: Object = globals.get("Object")?;
        let object_proto: Object = object.get("prototype")?;
        let array: Object = globals.get("Array")?;
        let function: Object = globals.get("Function")?;
        let function_proto: Object = function.get("prototype")?;
        let symbol: Object = globals.get("Symbol")?;
        let symbol_for: Function = symbol.get("for")?;

        Ok(Self {
            tag: object_proto.get("toString")?,
            descriptor: object.get("getOwnPropertyDescriptor")?,
            has_own: object.get("hasOwn")?,
            array_from: array.get("from")?,
            source: function_proto.get("toString")?,
            string: globals.get("String")?,
            custom: symbol_for.call(("nodejs.util.inspect.custom",))?,
        })
    }
}

struct Inspector<'a, 'js> {
    ctx: Ctx<'js>,
    modules: &'a dyn Modules,
    tools: Tools<'js>,
    depth: usize,
    // The objects being formatted right now, outermost first: meeting one again is a cycle.
    seen: Vec<Object<'js>>,
    // Targets of cycles in the order they were found; the position is their `*N` number.
    circular: Vec<Object<'js>>,
    indentation: usize,
    current_depth: usize,
}

/// What an object is, which decides its braces and entries.
enum Kind {
    Array,
    TypedArray,
    Map,
    Set,
    Function,
    Error,
    Date,
    RegExp,
    Promise,
    ArrayBuffer,
    Weak,
    Boxed,
    Plain,
}

/// The parts of an object's text, before they are joined into one line or many.
struct Parts {
    base: String,
    open: String,
    close: &'static str,
    entries: Vec<String>,
    // Entries of an array are laid out in columns when there are many of them.
    array: bool,
    numeric: bool,
}

impl<'a, 'js> Inspector<'a, 'js> {
    fn new(ctx: Ctx<'js>, depth: usize, modules: &'a dyn Modules) -> Result<Self> {
        Ok(Self {
            tools: Tools::new(&ctx)?,
            ctx,
            modules,
            depth,
            seen: Vec::new(),
            circular: Vec::new(),
            indentation: 0,
            current_depth: 0,
        })
    }

    /// `level` is how many objects enclose `value`; the top one is 0.
    fn value(&mut self, value: &Value<'js>, level: usize) -> Result<String> {
        if let Some(text) = self.primitive(value)? {
            return Ok(text);
        }

        let Some(object) = value.as_object() else {
            return Ok("[unprintable]".to_string());
        };

        if let Some(at) = self.seen.iter().position(|open| open == object) {
            let number = self.circular_number(&self.seen[at].clone());

            return Ok(format!("[Circular *{number}]"));
        }

        self.object(object, level)
    }

    fn primitive(&self, value: &Value<'js>) -> Result<Option<String>> {
        let text = match value.type_of() {
            Type::Undefined | Type::Uninitialized => "undefined".to_string(),
            Type::Null => "null".to_string(),
            Type::Bool => value.as_bool().unwrap_or_default().to_string(),
            Type::Int | Type::Float => number(value),
            Type::String => quote(&value.get::<String>()?),
            Type::BigInt => format!("{}n", value.get::<Coerced<String>>()?.0),
            Type::Symbol => self.tools.string.call((value.clone(),))?,
            _ => return Ok(None),
        };

        Ok(Some(text))
    }

    fn circular_number(&mut self, target: &Object<'js>) -> usize {
        if let Some(at) = self.circular.iter().position(|known| known == target) {
            return at + 1;
        }

        self.circular.push(target.clone());

        self.circular.len()
    }

    fn object(&mut self, object: &Object<'js>, level: usize) -> Result<String> {
        if let Some(text) = self.custom(object, level)? {
            return Ok(text);
        }

        let constructor = self.constructor_name(object)?;
        let kind = self.kind(object)?;
        let keys = self.keys(object, &kind)?;

        // Nothing inside: it is shown in full however deep it sits, and it does not count as
        // a level of nesting for the line-breaking rule.
        if self.is_trivial(object, &kind, &keys)? {
            let parts = self.parts(object, &kind, constructor.as_deref(), &keys, level + 1)?;

            return Ok(self.join(parts, level + 1));
        }

        if level > self.depth || self.seen.len() >= MAX_DEPTH {
            return Ok(depth_marker(&kind, constructor.as_deref()));
        }

        self.seen.push(object.clone());
        self.current_depth = level + 1;

        let parts = self.parts(object, &kind, constructor.as_deref(), &keys, level + 1);

        self.seen.pop();

        let mut parts = parts?;

        if let Some(at) = self.circular.iter().position(|known| known == object) {
            let reference = format!("<ref *{}>", at + 1);

            parts.base = match parts.base.is_empty() {
                true => reference,
                false => format!("{reference} {}", parts.base),
            };
        }

        Ok(self.join(parts, level + 1))
    }

    /// The text from the object's own `inspect.custom` method, when it has one. Anything but
    /// a string is inspected in its place; the object itself would loop for ever.
    fn custom(&mut self, object: &Object<'js>, level: usize) -> Result<Option<String>> {
        let method: Value = object.get(self.tools.custom.clone())?;

        let Some(method) = method.as_function() else {
            return Ok(None);
        };

        let left = self.depth as f64 - level as f64;
        let options = Object::new(self.ctx.clone())?;
        let result: Value = method.call((This(object.clone()), left, options))?;

        if result.as_object() == Some(object) {
            return Ok(None);
        }

        let Some(text) = result.as_string() else {
            if self.seen.len() >= MAX_DEPTH {
                return Ok(None);
            }

            self.seen.push(object.clone());

            let shown = self.value(&result, level);

            self.seen.pop();

            return shown.map(Some);
        };

        // Lines after the first line up with the entries around the object.
        let pad = " ".repeat(self.indentation);

        Ok(Some(text.to_string()?.replace('\n', &format!("\n{pad}"))))
    }

    /// True when the object has no entries and no properties to show.
    fn is_trivial(&self, object: &Object<'js>, kind: &Kind, keys: &[Value<'js>]) -> Result<bool> {
        if !keys.is_empty() {
            return Ok(false);
        }

        Ok(match kind {
            Kind::Array | Kind::TypedArray => object.get::<_, usize>("length")? == 0,
            Kind::Set | Kind::Map => object.get::<_, usize>("size")? == 0,
            Kind::Error => !self.owns_key(object, "cause")?,
            Kind::Promise | Kind::ArrayBuffer | Kind::Weak => false,
            _ => true,
        })
    }

    fn kind(&self, object: &Object<'js>) -> Result<Kind> {
        if object.is_array() {
            return Ok(Kind::Array);
        }

        if object.as_function().is_some() {
            return Ok(Kind::Function);
        }

        if object.is_error() {
            return Ok(Kind::Error);
        }

        if object.as_promise().is_some() {
            return Ok(Kind::Promise);
        }

        let tag: String = self.tools.tag.call((This(object.clone()),))?;
        let tag = tag.trim_start_matches("[object ").trim_end_matches(']');

        Ok(match tag {
            "Map" => Kind::Map,
            "Set" => Kind::Set,
            "Date" => Kind::Date,
            "RegExp" => Kind::RegExp,
            "ArrayBuffer" => Kind::ArrayBuffer,
            "WeakMap" | "WeakSet" => Kind::Weak,
            "Number" | "String" | "Boolean" | "Symbol" | "BigInt" => Kind::Boxed,
            _ if is_typed_array(tag) => Kind::TypedArray,
            _ => Kind::Plain,
        })
    }

    /// The name of the first constructor up the prototype chain that the object is an
    /// instance of, as Node finds it; `None` for an object without a prototype.
    fn constructor_name(&self, object: &Object<'js>) -> Result<Option<String>> {
        let mut current = Some(object.clone());

        for _ in 0..1000 {
            let Some(step) = current else {
                break;
            };

            let descriptor: Value = self.tools.descriptor.call((step.clone(), "constructor"))?;

            if let Some(descriptor) = descriptor.as_object() {
                let found: Value = descriptor.get("value")?;

                if let Some(function) = found.as_function() {
                    let name: String = function.get("name").unwrap_or_default();

                    if !name.is_empty() && object.is_instance_of(&found) {
                        return Ok(Some(name));
                    }
                }
            }

            current = step.get_prototype();
        }

        Ok(None)
    }

    fn parts(
        &mut self,
        object: &Object<'js>,
        kind: &Kind,
        constructor: Option<&str>,
        keys: &[Value<'js>],
        level: usize,
    ) -> Result<Parts> {
        let mut parts = Parts {
            base: String::new(),
            open: String::new(),
            close: "}",
            entries: Vec::new(),
            array: false,
            numeric: false,
        };

        let prefix = prefix(constructor);
        match kind {
            Kind::Array => {
                let length: usize = object.get("length")?;

                parts.open = array_open(constructor, "Array", length);
                parts.close = "]";
                parts.array = true;
                self.array_entries(object, length, level, &mut parts)?;
            }
            Kind::TypedArray => {
                let length: usize = object.get("length")?;
                let name = constructor.unwrap_or("TypedArray");

                parts.open = format!("{name}({length}) [");
                parts.close = "]";
                parts.array = true;
                self.array_entries(object, length, level, &mut parts)?;
            }
            Kind::Set => {
                let items = self.items(object)?;

                parts.open = collection_open(constructor, "Set", items.len());

                for item in self.cap(&items) {
                    parts.entries.push(self.nested(&item, level)?);
                }

                self.more_items(items.len(), &mut parts);
            }
            Kind::Map => {
                let items = self.items(object)?;

                parts.open = collection_open(constructor, "Map", items.len());

                for pair in self.cap(&items) {
                    self.indentation += 2;

                    let shown = self.map_entry(&pair, level);

                    self.indentation -= 2;
                    parts.entries.push(shown?);
                }

                self.more_items(items.len(), &mut parts);
            }
            Kind::Function => {
                parts.base = self.function_base(object, constructor)?;
                parts.open = "{".to_string();
            }
            Kind::Error => {
                parts.base = self.error_base(object, constructor);
                parts.open = "{".to_string();
            }
            Kind::Date => {
                parts.base = self.date_base(object)?;
                parts.open = "{".to_string();
            }
            Kind::RegExp => {
                parts.base = self.tools.string.call((object.clone(),))?;
                parts.open = "{".to_string();
            }
            Kind::Boxed => {
                parts.base = self.boxed_base(object, constructor)?;
                parts.open = "{".to_string();
            }
            Kind::Promise => {
                parts.open = "Promise {".to_string();
                self.promise_entries(object, level, &mut parts)?;
            }
            Kind::Weak => {
                parts.open = format!("{} {{", constructor.unwrap_or("WeakMap"));
                parts.entries.push("<items unknown>".to_string());
            }
            Kind::ArrayBuffer => {
                parts.open = format!("{} {{", constructor.unwrap_or("ArrayBuffer"));
                self.buffer_entries(object, &mut parts);
            }
            Kind::Plain => parts.open = format!("{prefix}{{"),
        }

        self.property_entries(object, kind, keys, level, &mut parts)?;

        Ok(parts)
    }

    fn array_entries(
        &mut self,
        object: &Object<'js>,
        length: usize,
        level: usize,
        parts: &mut Parts,
    ) -> Result<()> {
        let mut index = 0;
        let mut numeric = true;

        while index < length && parts.entries.len() < MAX_ENTRIES {
            if !self.owns(object, index)? {
                let start = index;

                while index < length && index - start < MAX_HOLES && !self.owns(object, index)? {
                    index += 1;
                }

                let holes = index - start;
                let plural = if holes == 1 { "" } else { "s" };

                parts.entries.push(format!("<{holes} empty item{plural}>"));
                numeric = false;

                if holes == MAX_HOLES {
                    break;
                }

                continue;
            }

            let item: Value = object.get(index as u32)?;

            numeric &= matches!(item.type_of(), Type::Int | Type::Float | Type::BigInt);
            parts.entries.push(self.nested(&item, level)?);
            index += 1;
        }

        if index < length {
            let rest: Value = object.get(index as u32)?;

            numeric &= matches!(rest.type_of(), Type::Int | Type::Float | Type::BigInt);
            parts.entries.push(more_items_text(length - index));
        }

        parts.numeric = numeric;

        Ok(())
    }

    /// The members of a Map (as `[key, value]` pairs) or a Set, in order.
    fn items(&self, object: &Object<'js>) -> Result<Vec<Value<'js>>> {
        let list: rquickjs::Array = self.tools.array_from.call((object.clone(),))?;

        list.iter::<Value>().collect()
    }

    fn cap(&self, items: &[Value<'js>]) -> Vec<Value<'js>> {
        items.iter().take(MAX_ENTRIES).cloned().collect()
    }

    fn more_items(&self, total: usize, parts: &mut Parts) {
        if total > MAX_ENTRIES {
            parts.entries.push(more_items_text(total - MAX_ENTRIES));
        }
    }

    fn map_entry(&mut self, pair: &Value<'js>, level: usize) -> Result<String> {
        let Some(pair) = pair.as_array() else {
            return Ok("[unprintable]".to_string());
        };

        let key: Value = pair.get(0)?;
        let item: Value = pair.get(1)?;

        Ok(format!(
            "{} => {}",
            self.value(&key, level)?,
            self.value(&item, level)?
        ))
    }

    fn promise_entries(
        &mut self,
        object: &Object<'js>,
        level: usize,
        parts: &mut Parts,
    ) -> Result<()> {
        let Some(promise) = object.as_promise() else {
            return Ok(());
        };

        match promise.state() {
            PromiseState::Pending => parts.entries.push("<pending>".to_string()),
            PromiseState::Resolved => {
                let result: Value = promise.finish()?;

                parts.entries.push(self.nested(&result, level)?);
            }
            PromiseState::Rejected => {
                let reason = match promise.result::<Value>() {
                    Some(Err(_)) => self.ctx.catch(),
                    _ => Value::new_undefined(self.ctx.clone()),
                };

                parts
                    .entries
                    .push(format!("<rejected> {}", self.nested(&reason, level)?));
            }
        }

        Ok(())
    }

    fn buffer_entries(&mut self, object: &Object<'js>, parts: &mut Parts) {
        let Some(buffer) = ArrayBuffer::from_value(object.clone().into_value()) else {
            return;
        };

        // SAFETY: the bytes are copied out at once; no JS runs while the slice lives.
        let bytes = unsafe { buffer.as_bytes() }.unwrap_or_default().to_vec();
        let shown: Vec<String> = bytes
            .iter()
            .take(50)
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let more = match bytes.len() > 50 {
            true => format!(
                " ... {} more byte{}",
                bytes.len() - 50,
                plural(bytes.len() - 50)
            ),
            false => String::new(),
        };

        parts
            .entries
            .push(format!("[Uint8Contents]: <{}{more}>", shown.join(" ")));
        parts.entries.push(format!("[byteLength]: {}", bytes.len()));
    }

    fn function_base(&self, object: &Object<'js>, constructor: Option<&str>) -> Result<String> {
        let source: String = self.tools.source.call((This(object.clone()),))?;
        let name: String = object.get("name").unwrap_or_default();

        if source.starts_with("class") {
            return self.class_base(object, &name, constructor);
        }

        let tag: String = self.tools.tag.call((This(object.clone()),))?;
        let tag = tag.trim_start_matches("[object ").trim_end_matches(']');
        let kind = match tag.ends_with("Function") {
            true => tag,
            false => "Function",
        };

        let mut base = format!("[{kind}");

        if constructor.is_none() {
            base.push_str(" (null prototype)");
        }

        match name.is_empty() {
            true => base.push_str(" (anonymous)"),
            false => base.push_str(&format!(": {name}")),
        }

        base.push(']');

        Ok(base)
    }

    fn class_base(
        &self,
        object: &Object<'js>,
        name: &str,
        constructor: Option<&str>,
    ) -> Result<String> {
        let mut base = match name.is_empty() {
            true => "[class (anonymous)".to_string(),
            false => format!("[class {name}"),
        };

        if let Some(constructor) = constructor.filter(|name| *name != "Function") {
            base.push_str(&format!(" [{constructor}]"));
        }

        if let Some(parent) = object.get_prototype() {
            let parent_name: String = parent.get("name").unwrap_or_default();

            if !parent_name.is_empty() {
                base.push_str(&format!(" extends {parent_name}"));
            }
        }

        base.push(']');

        Ok(base)
    }

    // The stack begins with `name: message` as the error had it; the line is made here again,
    // with the class shown, and the frames follow.
    // As in Node, an error whose name is not its class shows the class: `DOMException
    // [AbortError]: m`, or `ValidationError: m` for a subclass that kept the name `Error`.
    fn error_base(&self, error: &Object<'js>, constructor: Option<&str>) -> String {
        let name: String = error.get("name").unwrap_or_else(|_| "Error".to_string());
        let message: String = error.get("message").unwrap_or_default();
        let stack: String = error.get("stack").unwrap_or_default();
        let own = match message.is_empty() {
            true => name.clone(),
            false => format!("{name}: {message}"),
        };
        let stack = match stack.strip_prefix(&own) {
            Some(frames) if frames.is_empty() || frames.starts_with('\n') => {
                frames.trim_start_matches('\n').to_string()
            }
            _ => stack,
        };
        let named = match constructor {
            Some(class) if name.ends_with("Error") && class != name => {
                match class.contains(&name) {
                    true => class.to_string(),
                    false => format!("{class} [{name}]"),
                }
            }
            _ => name,
        };
        let head = match message.is_empty() {
            true => named,
            false => format!("{named}: {message}"),
        };

        if stack.is_empty() {
            return format!("[{head}]");
        }

        let frames = crate::stack::remap(stack.trim_end(), self.modules);
        let text = format!("{head}\n{frames}");

        // Frames of an error nested in an object line up with its other entries.
        if self.indentation == 0 {
            return text;
        }

        let pad = " ".repeat(self.indentation);

        text.lines().collect::<Vec<_>>().join(&format!("\n{pad}"))
    }

    fn date_base(&self, date: &Object<'js>) -> Result<String> {
        let method: Function = date.get("toISOString")?;

        // An invalid date throws a RangeError; Node prints it as the text below.
        Ok(method.call((This(date.clone()),)).unwrap_or_else(|_| {
            let _ = self.ctx.catch();

            "Invalid Date".to_string()
        }))
    }

    fn boxed_base(&self, object: &Object<'js>, constructor: Option<&str>) -> Result<String> {
        let method: Function = object.get("valueOf")?;
        let inner: Value = method.call((This(object.clone()),))?;
        let shown = self.primitive(&inner)?.unwrap_or_default();

        Ok(format!("[{}: {shown}]", constructor.unwrap_or("Object")))
    }

    /// The own enumerable properties (strings and symbols) that are shown as `key: value`:
    /// not the indices of an array, and not what an error already says in its first lines.
    fn keys(&self, object: &Object<'js>, kind: &Kind) -> Result<Vec<Value<'js>>> {
        let filter = Filter::new().string().symbol().enum_only();
        let all: Vec<Value> = object.own_keys::<Value>(filter).collect::<Result<_>>()?;
        let mut shown = Vec::new();

        for key in all {
            let name = self.key_name(&key)?;
            let indexed = matches!(kind, Kind::Array | Kind::TypedArray | Kind::Boxed);
            let described = matches!(kind, Kind::Error) && (name == "stack" || name == "message");

            if (indexed && is_index(&name)) || described {
                continue;
            }

            shown.push(key);
        }

        Ok(shown)
    }

    fn property_entries(
        &mut self,
        object: &Object<'js>,
        kind: &Kind,
        keys: &[Value<'js>],
        level: usize,
        parts: &mut Parts,
    ) -> Result<()> {
        for key in keys {
            let name = self.key_name(key)?;
            let text = self.property(object, key, &name, level)?;

            parts.entries.push(text);
        }

        if matches!(kind, Kind::Error) && self.owns_key(object, "cause")? {
            let cause: Value = object.get("cause")?;

            parts
                .entries
                .push(format!("[cause]: {}", self.nested(&cause, level)?));
        }

        Ok(())
    }

    fn property(
        &mut self,
        object: &Object<'js>,
        key: &Value<'js>,
        name: &str,
        level: usize,
    ) -> Result<String> {
        let descriptor: Object = self.tools.descriptor.call((object.clone(), key.clone()))?;
        let getter = !descriptor.get::<_, Value>("get")?.is_undefined();
        let setter = !descriptor.get::<_, Value>("set")?.is_undefined();

        let text = match (getter, setter) {
            (true, true) => "[Getter/Setter]".to_string(),
            (true, false) => "[Getter]".to_string(),
            (false, true) => "[Setter]".to_string(),
            (false, false) => {
                let value: Value = descriptor.get("value")?;

                self.nested(&value, level)?
            }
        };

        Ok(format!("{}: {text}", property_name(name, key.is_symbol())))
    }

    /// A value one step inside an object: its own lines are indented two more spaces.
    fn nested(&mut self, value: &Value<'js>, level: usize) -> Result<String> {
        self.indentation += 2;

        let shown = self.value(value, level);

        self.indentation -= 2;

        shown
    }

    fn key_name(&self, key: &Value<'js>) -> Result<String> {
        match key.is_symbol() {
            true => self.tools.string.call((key.clone(),)),
            false => key.get::<String>(),
        }
    }

    fn owns(&self, object: &Object<'js>, index: usize) -> Result<bool> {
        self.tools.has_own.call((object.clone(), index as u32))
    }

    fn owns_key(&self, object: &Object<'js>, key: &str) -> Result<bool> {
        self.tools.has_own.call((object.clone(), key))
    }

    /// Joins the entries on one line when they are few and short, else one per line.
    fn join(&self, parts: Parts, level: usize) -> String {
        let Parts {
            base,
            open,
            close,
            mut entries,
            array,
            numeric,
        } = parts;

        // Nothing inside: a function, error or date is only its base, the rest are `{}`.
        if entries.is_empty() {
            return match base.is_empty() {
                true => format!("{open}{close}"),
                false => base,
            };
        }

        let before = entries.len();

        if array && before >= ARRAY_GROUPING_FROM {
            entries = self.group(entries, numeric);
        }

        let lead = match base.is_empty() {
            true => String::new(),
            false => format!("{base} "),
        };

        // Nesting deeper than COMPACT levels below this object keeps it from sharing a line.
        let shallow = self.current_depth - level < COMPACT;

        if shallow && entries.len() == before {
            let start = entries.len() + self.indentation + open.len() + base.len() + 10;
            let joined = entries.join(", ");

            if self.fits(&entries, start, &base) && !joined.contains('\n') {
                return format!("{lead}{open} {joined} {close}");
            }
        }

        let pad = format!("\n{}", " ".repeat(self.indentation));

        format!(
            "{lead}{open}{pad}  {}{pad}{close}",
            entries.join(&format!(",{pad}  "))
        )
    }

    fn fits(&self, entries: &[String], start: usize, base: &str) -> bool {
        let mut total = entries.len() + start;

        if total + entries.len() > BREAK_LENGTH {
            return false;
        }

        for entry in entries {
            total += width(entry);

            if total > BREAK_LENGTH {
                return false;
            }
        }

        base.is_empty() || !base.contains('\n')
    }

    /// Lays out many short entries in aligned columns, as Node does for arrays.
    fn group(&self, output: Vec<String>, numeric: bool) -> Vec<String> {
        let more = output
            .last()
            .is_some_and(|last| last.starts_with("... ") && last.contains(" more item"));
        let length = if more { output.len() - 1 } else { output.len() };
        let separator = 2;
        let lengths: Vec<usize> = output
            .iter()
            .take(length)
            .map(|entry| width(entry))
            .collect();
        let total: usize = lengths.iter().map(|len| len + separator).sum();
        let longest = lengths.iter().copied().max().unwrap_or(0);
        let widest = longest + separator;

        let fits = widest * 3 + self.indentation < BREAK_LENGTH
            && (total as f64 / widest as f64 > 5.0 || longest <= 6);

        if !fits {
            return output;
        }

        let average_bias = (widest as f64 - total as f64 / output.len() as f64).sqrt();
        let biased = (widest as f64 - 3.0 - average_bias).max(1.0);
        let columns = ((2.5 * biased * length as f64).sqrt() / biased)
            .round()
            .min(((BREAK_LENGTH - self.indentation) / widest) as f64)
            .min((COMPACT * 4) as f64)
            .min(15.0) as usize;

        if columns <= 1 {
            return output;
        }

        let column_widths: Vec<usize> = (0..columns)
            .map(|column| {
                let longest = (column..length)
                    .step_by(columns)
                    .map(|at| lengths[at])
                    .max();

                longest.unwrap_or(0) + separator
            })
            .collect();

        let mut rows = Vec::new();

        for start in (0..length).step_by(columns) {
            let end = (start + columns).min(length);
            let mut row = String::new();

            for at in start..end - 1 {
                let cell = format!("{}, ", output[at]);

                row.push_str(&pad(&cell, column_widths[at - start], numeric));
            }

            let last = end - 1;

            match numeric {
                true => row.push_str(&pad(
                    &output[last],
                    column_widths[last - start] - separator,
                    true,
                )),
                false => row.push_str(&output[last]),
            }

            rows.push(row);
        }

        if more {
            rows.push(output[length].clone());
        }

        rows
    }
}

/// Pads `text` to `target` characters: on the left for numbers, on the right for the rest.
fn pad(text: &str, target: usize, left: bool) -> String {
    let fill = " ".repeat(target.saturating_sub(width(text)));

    match left {
        true => format!("{fill}{text}"),
        false => format!("{text}{fill}"),
    }
}

fn width(text: &str) -> usize {
    text.encode_utf16().count()
}

fn plural(count: usize) -> &'static str {
    if count == 1 { "" } else { "s" }
}

fn more_items_text(count: usize) -> String {
    format!("... {count} more item{}", plural(count))
}

fn prefix(constructor: Option<&str>) -> String {
    match constructor {
        Some("Object") => String::new(),
        Some(name) => format!("{name} "),
        None => "[Object: null prototype] ".to_string(),
    }
}

/// `Map(2) {`, or `Name(2) [Map] {` for a subclass.
fn collection_open(constructor: Option<&str>, plain: &str, size: usize) -> String {
    match constructor {
        Some(name) if name == plain => format!("{plain}({size}) {{"),
        Some(name) => format!("{name}({size}) [{plain}] {{"),
        None => format!("[{plain}: null prototype]({size}) {{"),
    }
}

/// `[ ` for a plain array, `Name(3) [` for a subclass.
fn array_open(constructor: Option<&str>, plain: &str, length: usize) -> String {
    match constructor {
        Some(name) if name == plain => "[".to_string(),
        Some(name) => format!("{name}({length}) ["),
        None => format!("[{plain}: null prototype]({length}) ["),
    }
}

fn depth_marker(kind: &Kind, constructor: Option<&str>) -> String {
    match (kind, constructor) {
        (Kind::Array, _) => "[Array]".to_string(),
        (_, Some(name)) => format!("[{name}]"),
        (_, None) => "[Object: null prototype]".to_string(),
    }
}

fn is_typed_array(tag: &str) -> bool {
    matches!(
        tag,
        "Int8Array"
            | "Uint8Array"
            | "Uint8ClampedArray"
            | "Int16Array"
            | "Uint16Array"
            | "Int32Array"
            | "Uint32Array"
            | "Float32Array"
            | "Float64Array"
            | "BigInt64Array"
            | "BigUint64Array"
    )
}

fn is_index(name: &str) -> bool {
    !name.is_empty() && name.bytes().all(|byte| byte.is_ascii_digit())
}

fn number(value: &Value<'_>) -> String {
    let Some(number) = value.as_number() else {
        return "NaN".to_string();
    };

    // ToString turns -0 into "0"; console shows the sign, as Node does.
    if number == 0.0 && number.is_sign_negative() {
        return "-0".to_string();
    }

    value
        .get::<Coerced<String>>()
        .map(|text| text.0)
        .unwrap_or_else(|_| number.to_string())
}

/// A key as it is written in an object: bare when it is a plain identifier.
fn property_name(name: &str, is_symbol: bool) -> String {
    // Node 26 writes a symbol key as `Symbol(k): 1`, without brackets.
    if is_symbol {
        return name.to_string();
    }

    let mut chars = name.chars();
    let starts = chars
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || first == '_');

    match starts && chars.all(|ch| ch.is_ascii_alphanumeric() || ch == '_') {
        true => name.to_string(),
        false => quote(name),
    }
}

/// A string in quotes: single by default, double or backtick when that needs fewer escapes.
pub fn quote(text: &str) -> String {
    let quote = if !text.contains('\'') {
        '\''
    } else if !text.contains('"') {
        '"'
    } else if !text.contains('`') && !text.contains("${") {
        '`'
    } else {
        '\''
    };

    let mut out = String::with_capacity(text.len() + 2);

    out.push(quote);

    for ch in text.chars() {
        match ch {
            _ if ch == quote || ch == '\\' => {
                out.push('\\');
                out.push(ch);
            }
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '\u{0}'..='\u{1f}' | '\u{7f}'..='\u{9f}' => {
                out.push_str(&format!("\\x{:02X}", ch as u32))
            }
            _ => out.push(ch),
        }
    }

    out.push(quote);

    out
}
