//! The render path: the app hands over its `UiNode` tree, and this walks it
//! once — reading the engine's values in place, through the engine's C API
//! rather than rquickjs's wrappers — into the serialized JSON text the host
//! reads. The previous text stays parsed in Rust, so a rerender is walk,
//! diff, patch text: no serialized tree is ever built in JS.

use std::sync::{LazyLock, Mutex};

use rquickjs::{function::This, Ctx, Value};
use serde_json::{json, Value as Json};
use std::collections::HashMap;

/// Bounded by the parse of the walk's own text: serde_json stops at 128
/// nested values, and one node nests a few levels (object, props, children).
const MAX_DEPTH: usize = 48;

/// A pathological list (a sparse array of billions) stops here instead of
/// growing the text without limit.
const MAX_ENTRIES: usize = 1_000_000;

/// The parsed tree each window's previous render ended at, by label.
static PREVIOUS: LazyLock<Mutex<HashMap<String, Json>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

// The prop names as bytes: a key read through the engine's C API is a C
// string, and matching it against these compares bytes — no string is ever
// built for the check.

const F_KEY: &[u8] = b"key";
const F_ITEM_KEYS: &[u8] = b"itemKeys";

/// One child's segment: its own explicit key wins, then the item keys of a
/// list or virtual rows, then the parent's slots, then the index. `%` and `/`
/// in a key stay one segment, as the SDK's `segmentOf` does.
fn child_segment(
    parent_type: &str,
    item_keys: Option<&[String]>,
    slots: Option<&[String]>,
    child_key: Option<&str>,
    index: usize,
) -> String {
    if let Some(key) = child_key {
        return segment(key);
    }

    if parent_type == "list" || parent_type == "virtualRows" {
        if let Some(keys) = item_keys {
            return segment(&keys.get(index).cloned().unwrap_or_else(|| index.to_string()));
        }
    }

    if let Some(slots) = slots {
        if let Some(slot) = slots.get(index) {
            return slot.clone();
        }
    }

    index.to_string()
}

/// `%` and `/` in a key stay one segment, as the SDK's `segmentOf` does.
fn segment(text: &str) -> String {
    text.replace('%', "%25").replace('/', "%2F")
}

/// A value that JSON would drop: a function, a symbol, `undefined`.
fn dropped(value: &Value<'_>) -> bool {
    matches!(
        value.type_of(),
        rquickjs::Type::Undefined
            | rquickjs::Type::Function
            | rquickjs::Type::Symbol
            | rquickjs::Type::Constructor
    )
}

/// The entries of one plain object, taken straight from the engine: the
/// atoms' bytes are read where they live and every value arrives owned.
/// The caller frees the table and the atoms.
struct RawEntries<'js> {
    ctx: Ctx<'js>,
    tab: *mut rquickjs::qjs::JSPropertyEnum,
    count: u32,
    _node: Value<'js>,
}

impl<'js> RawEntries<'js> {
    fn of(ctx: &Ctx<'js>, value: &Value<'js>) -> Option<Self> {
        let mut tab: *mut rquickjs::qjs::JSPropertyEnum = std::ptr::null_mut();
        let mut count: u32 = 0;

        let flags = (rquickjs::qjs::JS_GPN_STRING_MASK | rquickjs::qjs::JS_GPN_ENUM_ONLY) as i32;

        // SAFETY: the table comes back owned by the caller, which frees the
        // atoms and the table itself below.
        let done = unsafe {
            rquickjs::qjs::JS_GetOwnPropertyNames(
                ctx.as_raw().as_ptr(),
                &mut tab,
                &mut count,
                value.as_raw(),
                flags,
            )
        };

        if done < 0 {
            ctx.catch();

            return None;
        }

        Some(Self {
            ctx: ctx.clone(),
            tab,
            count,
            _node: value.clone(),
        })
    }

    fn len(&self) -> usize {
        self.count as usize
    }

    /// The key's bytes, copied out of the engine: the C string it hands over
    /// is freed here, not kept.
    fn key(&self, index: usize) -> Option<Vec<u8>> {
        let entry = unsafe { &*self.tab.add(index) };
        let mut len: u64 = 0;

        // SAFETY: the string comes back owned by the caller and is freed below.
        let ptr =
            unsafe { rquickjs::qjs::JS_AtomToCStringLen(self.ctx.as_raw().as_ptr(), &mut len, entry.atom) };

        if ptr.is_null() {
            return None;
        }

        let bytes = unsafe { std::slice::from_raw_parts(ptr.cast::<u8>(), len as usize) }.to_vec();

        // SAFETY: the same pointer JS_AtomToCStringLen handed over.
        unsafe { rquickjs::qjs::JS_FreeCString(self.ctx.as_raw().as_ptr(), ptr) };

        Some(bytes)
    }

    /// The value of one entry by its atom, owned and freed on drop.
    fn value(&self, index: usize) -> Option<Value<'js>> {
        let entry = unsafe { &*self.tab.add(index) };

        // SAFETY: the value is owned, from this context.
        let value = unsafe {
            rquickjs::qjs::JS_GetProperty(self.ctx.as_raw().as_ptr(), self._node.as_raw(), entry.atom)
        };

        if value.tag == i64::from(rquickjs::qjs::JS_TAG_EXCEPTION) {
            self.ctx.catch();

            return None;
        }

        // SAFETY: the value is owned, from this context.
        Some(unsafe { Value::from_raw(self.ctx.clone(), value) })
    }
}

impl Drop for RawEntries<'_> {
    fn drop(&mut self) {
        // SAFETY: the table and its atoms are ours, taken from the engine.
        unsafe {
            for index in 0..self.count {
                let entry = &*self.tab.add(index as usize);

                rquickjs::qjs::JS_FreeAtom(self.ctx.as_raw().as_ptr(), entry.atom);
            }

            rquickjs::qjs::js_free(self.ctx.as_raw().as_ptr(), self.tab.cast());
        }
    }
}

/// The node field atoms, interned once per render instead of per node: every
/// node reads the same names, and an atom lives until it is freed.
struct Fields {
    ctx: *mut rquickjs::qjs::JSContext,
    id: rquickjs::qjs::JSAtom,
    type_: rquickjs::qjs::JSAtom,
    slots: rquickjs::qjs::JSAtom,
    events: rquickjs::qjs::JSAtom,
    children: rquickjs::qjs::JSAtom,
    props: rquickjs::qjs::JSAtom,
    to_json: rquickjs::qjs::JSAtom,
}

impl Fields {
    fn new(ctx: &Ctx<'_>) -> Self {
        let raw = ctx.as_raw().as_ptr();
        let atom = |name: &str| {
            // SAFETY: the atom is freed in Drop, from the same context.
            unsafe { rquickjs::qjs::JS_NewAtomLen(raw, name.as_ptr().cast(), name.len() as u64) }
        };

        Self {
            ctx: raw,
            id: atom("id"),
            type_: atom("type"),
            slots: atom("slots"),
            events: atom("events"),
            children: atom("children"),
            props: atom("props"),
            to_json: atom("toJSON"),
        }
    }
}

impl Drop for Fields {
    fn drop(&mut self) {
        // SAFETY: the atoms are ours, from this context.
        unsafe {
            for atom in [
                self.id,
                self.type_,
                self.slots,
                self.events,
                self.children,
                self.props,
                self.to_json,
            ] {
                rquickjs::qjs::JS_FreeAtom(self.ctx, atom);
            }
        }
    }
}

fn push_escaped_chars(text: &str, out: &mut String) {
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
}

/// A JSON string from the engine's bytes: quotes, backslashes and control
/// characters are escaped, a lone surrogate (which the engine keeps as
/// WTF-8) becomes its `\u` escape as `JSON.stringify` writes it, and only
/// truly invalid bytes are replaced.
fn push_json_bytes(bytes: &[u8], out: &mut String) {
    out.push('"');

    let mut index = 0;

    while index < bytes.len() {
        let rest = &bytes[index..];

        match std::str::from_utf8(rest) {
            Ok(text) => {
                push_escaped_chars(text, out);

                break;
            }
            Err(error) => {
                let valid = error.valid_up_to();

                push_escaped_chars(std::str::from_utf8(&rest[..valid]).unwrap_or(""), out);

                index += valid;

                let rest = &bytes[index..];

                if rest.len() >= 3 && rest[0] == 0xED && (0xA0..=0xBF).contains(&rest[1]) && (0x80..=0xBF).contains(&rest[2]) {
                    let code = 0xD000 | ((u32::from(rest[1]) & 0x3F) << 6) | (u32::from(rest[2]) & 0x3F);

                    out.push_str(&format!("\\u{code:04x}"));
                    index += 3;

                    continue;
                }

                out.push('\u{FFFD}');
                index += error.error_len().unwrap_or(rest.len()).max(1);
            }
        }
    }

    out.push('"');
}

/// The escaped text of a Rust string.
fn push_escaped(text: &str, out: &mut String) {
    push_json_bytes(text.as_bytes(), out);
}

/// A number the way `JSON.stringify` prints it: the non-finite ones are null.
fn push_number(number: f64, out: &mut String) {
    if number.is_nan() || number.is_infinite() {
        out.push_str("null");

        return;
    }

    out.push_str(&format_number(number));
}

/// A value as `JSON.stringify` would write it, straight from the engine.
fn value_raw<'js>(ctx: &Ctx<'js>, value: &Value<'js>, depth: usize, out: &mut String, fields: &Fields) {
    if depth > MAX_DEPTH || dropped(value) || value.is_null() {
        out.push_str("null");

        return;
    }

    if let Some(flag) = value.as_bool() {
        out.push_str(if flag { "true" } else { "false" });

        return;
    }

    if let Some(number) = value.as_number() {
        push_number(number, out);

        return;
    }

    if value.is_string() {
        // SAFETY: the C string is ours until freed; the bytes are UTF-8.
        let bytes = unsafe {
            let mut len: u64 = 0;
            let ptr = rquickjs::qjs::JS_ToCStringLen2(ctx.as_raw().as_ptr(), &mut len, value.as_raw(), false);

            if ptr.is_null() {
                ctx.catch();

                out.push_str("null");

                return;
            }

            std::slice::from_raw_parts(ptr.cast::<u8>(), len as usize)
        };

        push_json_bytes(bytes, out);

        // SAFETY: the same pointer JS_ToCStringLen2 handed over; for strings
        // living inside the JS heap it is a no-op, for copies it frees.
        unsafe { rquickjs::qjs::JS_FreeCString(ctx.as_raw().as_ptr(), bytes.as_ptr().cast()) };

        return;
    }

    // `JSON.stringify` hands an object with `toJSON` (a Date above all) over
    // to it first, and writes what it answers.
    if let Some(object) = value.as_object() {
        // SAFETY: the atom lives for the whole render, and the value is owned.
        let raw = unsafe { rquickjs::qjs::JS_GetProperty(ctx.as_raw().as_ptr(), object.as_raw(), fields.to_json) };

        if raw.tag == i64::from(rquickjs::qjs::JS_TAG_EXCEPTION) {
            ctx.catch();

            out.push_str("null");

            return;
        }

        // SAFETY: the value is owned, from this context.
        let hook = unsafe { Value::from_raw(ctx.clone(), raw) };

        if let Some(call) = hook.as_function() {
            match call.call::<_, Value>((This(object.clone()),)) {
                Ok(replaced) => {
                    value_raw(ctx, &replaced, depth + 1, out, fields);

                    return;
                }
                Err(_) => {
                    ctx.catch();

                    out.push_str("null");

                    return;
                }
            }
        }
    }

    if let Some(array) = value.as_array() {
        out.push('[');

        for index in 0..array.len().min(MAX_ENTRIES) {
            if index > 0 {
                out.push(',');
            }

            match array.get::<Value>(index) {
                Ok(item) => value_raw(ctx, &item, depth + 1, out, fields),
                Err(_) => out.push_str("null"),
            }
        }

        out.push(']');

        return;
    }

    let Some(entries) = RawEntries::of(ctx, value) else {
        out.push_str("null");

        return;
    };

    out.push('{');

    let mut first = true;

    for index in 0..entries.len().min(MAX_ENTRIES) {
        let item = entries.value(index);

        // JSON drops a pair whose value is a function, symbol or undefined.
        if matches!(&item, Some(value) if dropped(value)) {
            continue;
        }

        if !first {
            out.push(',');
        }

        first = false;

        match entries.key(index) {
            Some(bytes) => push_json_bytes(&bytes, out),
            None => out.push_str("\"\""),
        }

        out.push(':');

        match &item {
            Some(value) => value_raw(ctx, value, depth + 1, out, fields),
            None => out.push_str("null"),
        }
    }

    out.push('}');
}

/// A number the way `String(number)` prints it: plain digits between 1e-6
/// and 1e21, an exponent outside that, and the named values for the rest.
fn format_number(number: f64) -> String {
    if number.is_nan() {
        return String::from("NaN");
    }

    if number == 0.0 {
        return String::from("0");
    }

    if number.is_infinite() {
        return String::from(if number > 0.0 { "Infinity" } else { "-Infinity" });
    }

    let abs = number.abs();

    // Rust prints the shortest form that round-trips, the same digits JS
    // picks; only the notation differs, so the plain range is already equal.
    if (1e-6..1e21).contains(&abs) {
        return format!("{number}");
    }

    let text = format!("{number:e}");
    let (mantissa, exponent) = text.split_once('e').unwrap_or((&text, "0"));
    let sign = if exponent.starts_with('-') { "" } else { "+" };

    format!("{mantissa}e{sign}{exponent}")
}

/// The node's serialized text, written straight from the engine's values.
#[allow(clippy::needless_pass_by_value, clippy::too_many_arguments)]
fn write_node<'js>(
    ctx: &Ctx<'js>,
    node: &Value<'js>,
    fields: &Fields,
    parent_path: &str,
    parent: Option<(&str, Option<&[String]>, Option<&[String]>)>,
    index: usize,
    depth: usize,
    text: &mut String,
) -> Option<()> {
    if depth > MAX_DEPTH {
        return None;
    }

    let mut id = 0f64;
    let mut type_text = String::new();
    let mut slots: Option<Vec<String>> = None;
    let mut events: Option<Value> = None;
    let mut key: Option<String> = None;
    let mut item_keys: Option<Vec<String>> = None;

    // The node-level fields are fixed; direct reads skip the per-node
    // property table and its atoms, which the arbitrary props still need.
    let field = |atom: rquickjs::qjs::JSAtom| -> Option<Value> {
        // SAFETY: the atom lives for the whole render, and the value is owned.
        let value = unsafe { rquickjs::qjs::JS_GetProperty(ctx.as_raw().as_ptr(), node.as_raw(), atom) };

        if value.tag == i64::from(rquickjs::qjs::JS_TAG_EXCEPTION) {
            ctx.catch();

            return None;
        }

        // SAFETY: the value is owned, from this context.
        let owned = unsafe { Value::from_raw(ctx.clone(), value) };

        // An absent field reads as undefined, and reads as absent here.
        if owned.is_undefined() {
            return None;
        }

        Some(owned)
    };

    if let Some(value) = field(fields.id) {
        id = value.as_number().unwrap_or(0f64);
    }

    if let Some(value) = field(fields.type_) {
        type_text = value.as_string().and_then(|text| text.to_string().ok()).unwrap_or_default();
    }

    if let Some(value) = field(fields.slots) {
        slots = value.as_array().and_then(|array| {
            array
                .iter::<Value>()
                .collect::<Result<Vec<_>, _>>()
                .ok()
                .map(|items| {
                    items
                        .iter()
                        .filter_map(|slot| slot.as_string().and_then(|text| text.to_string().ok()))
                        .collect()
                })
        });
    }

    if let Some(value) = field(fields.events) {
        events = Some(value);
    }

    let children = field(fields.children);

    text.push_str("{\"id\":");
    push_number(id, text);
    text.push_str(",\"type\":");
    push_escaped(&type_text, text);
    text.push_str(",\"props\":{");

    let mut props_first = true;

    if let Some(props_value) = field(fields.props) {
        let Some(props) = RawEntries::of(ctx, &props_value) else { return None };

        for prop in 0..props.len() {
            let Some(bytes) = props.key(prop) else { continue };

            let Some(item) = props.value(prop) else { continue };

            if bytes == F_KEY {
                key = match item.as_string().and_then(|text| text.to_string().ok()) {
                    Some(text) => Some(text),
                    None => item.as_number().map(format_number),
                };
            }

            if bytes == F_ITEM_KEYS {
                item_keys = item.as_array().and_then(|array| {
                    array
                        .iter::<Value>()
                        .collect::<Result<Vec<_>, _>>()
                        .ok()
                        .map(|items| {
                            items
                                .iter()
                                .enumerate()
                                .map(|(index, entry)| {
                                    entry
                                        .as_string()
                                        .and_then(|text| text.to_string().ok())
                                        .unwrap_or_else(|| {
                                            entry.as_number().map(format_number).unwrap_or_else(|| index.to_string())
                                        })
                                })
                                .collect()
                        })
                });
            }

            if dropped(&item) {
                continue;
            }

            if !props_first {
                text.push(',');
            }

            props_first = false;

            push_json_bytes(&bytes, text);
            text.push(':');

            value_raw(ctx, &item, depth + 1, text, fields);
        }
    }

    // A root takes its own key or the index; a node under a parent may also
    // take the parent's item keys or slots.
    let segment = match parent {
        None => key.as_deref().map(segment).unwrap_or_else(|| index.to_string()),
        Some((parent_type, item_keys, slots)) => {
            child_segment(parent_type, item_keys.as_deref(), slots.as_deref(), key.as_deref(), index)
        }
    };

    let path = format!("{parent_path}/{segment}");

    text.push_str("},\"path\":");
    push_escaped(&path, text);

    if let Some(children_value) = &children {
        let Some(array) = children_value.as_array() else { return None };

        text.push_str(",\"children\":[");

        for (index, child) in array.iter::<Value>().enumerate() {
            if index >= MAX_ENTRIES {
                return None;
            }

            let Ok(child) = child else { return None };

            if index > 0 {
                text.push(',');
            }

            let info = (type_text.as_str(), item_keys.as_deref(), slots.as_deref());

            write_node(ctx, &child, fields, &path, Some(info), index, depth + 1, text)?;
        }

        text.push(']');
    }

    if let Some(events_value) = &events {
        let Some(array) = events_value.as_array() else { return None };

        text.push_str(",\"events\":[");

        for (index, event) in array.iter::<Value>().enumerate() {
            if index >= MAX_ENTRIES {
                return None;
            }

            if index > 0 {
                text.push(',');
            }

            let Ok(event) = event else { return None };

            if event.is_string() {
                // SAFETY: read and escaped in one place, freed after.
                unsafe {
                    let mut len: u64 = 0;
                    let ptr = rquickjs::qjs::JS_ToCStringLen2(ctx.as_raw().as_ptr(), &mut len, event.as_raw(), false);

                    if !ptr.is_null() {
                        let bytes = std::slice::from_raw_parts(ptr.cast::<u8>(), len as usize);

                        push_json_bytes(bytes, text);

                        rquickjs::qjs::JS_FreeCString(ctx.as_raw().as_ptr(), ptr);
                    }
                }
            }
        }

        text.push(']');
    }

    text.push('}');

    Some(())
}

/// The whole render: walk the app's nodes into text, diff against the tree
/// the window's previous call left, and answer with the patch text — or the
/// full tree when nothing can be matched. The parsed next tree stays as that
/// window's cache.
fn entry<'a>(value: &'a Json, name: &str) -> Option<&'a Json> {
    value.as_object().and_then(|map| map.get(name))
}

fn children_of(value: &Json) -> &[Json] {
    static NONE: Vec<Json> = Vec::new();

    entry(value, "children").and_then(|children| children.as_array()).unwrap_or(&NONE)
}

fn path_of(value: &Json) -> &str {
    entry(value, "path").and_then(|path| path.as_str()).unwrap_or("")
}

fn same_events(a: Option<&Json>, b: Option<&Json>) -> bool {
    let a = a.and_then(Json::as_array);
    let b = b.and_then(Json::as_array);

    match (a, b) {
        (None, None) => true,
        (Some(a), None) | (None, Some(a)) => a.is_empty(),
        (Some(a), Some(b)) => a == b,
    }
}

fn same_own_props(previous: &Json, next: &Json) -> bool {
    if entry(previous, "type") != entry(next, "type") {
        return false;
    }

    if !same_events(entry(previous, "events"), entry(next, "events")) {
        return false;
    }

    let (a, b) = (entry(previous, "props"), entry(next, "props"));

    match (a, b) {
        (Some(a), Some(b)) => a == b,
        (None, None) => true,
        (Some(a), None) | (None, Some(a)) => a.as_object().is_none_or(|map| map.is_empty()),
    }
}

fn same_child_paths(previous: &Json, next: &Json) -> bool {
    let (a, b) = (children_of(previous), children_of(next));

    a.len() == b.len() && a.iter().zip(b.iter()).all(|(x, y)| path_of(x) == path_of(y))
}

struct ChildOps {
    patches: Vec<Json>,
    before: Vec<(String, usize)>,
}

fn children_by_path(children: &[Json]) -> Option<Vec<(String, usize)>> {
    let mut by_path = Vec::with_capacity(children.len());

    for (index, child) in children.iter().enumerate() {
        let path = path_of(child).to_string();

        if by_path.iter().any(|(seen, _)| *seen == path) {
            return None;
        }

        by_path.push((path, index));
    }

    Some(by_path)
}

/// Insert, remove and move operations that turn the children of `previous`
/// into those of `next`; `None` when one whole node is cheaper than the edits.
fn keyed_child_ops(previous: &Json, next: &Json) -> Option<ChildOps> {
    let before_children = children_of(previous);
    let after_children = children_of(next);

    if before_children.is_empty() || after_children.is_empty() {
        return None;
    }

    let before = children_by_path(before_children)?;
    let after = children_by_path(after_children)?;

    let in_after = |path: &str| after.iter().any(|(seen, _)| seen == path);

    // Past this many operations one full node is cheaper than the edits.
    let limit = std::cmp::max(16, after_children.len() >> 1);
    let mut ops = Vec::new();
    let mut order: Vec<String> = Vec::new();

    for child in before_children {
        let path = path_of(child);

        if in_after(path) {
            order.push(path.to_string());
        } else {
            ops.push(json!({"op": "remove", "path": path, "node": {}}));
        }
    }

    if ops.len() > limit {
        return None;
    }

    for (index, child) in after_children.iter().enumerate() {
        let path = path_of(child);

        if order.get(index).map(String::as_str) == Some(path) {
            continue;
        }

        if ops.len() > limit {
            return None;
        }

        if !before.iter().any(|(seen, _)| seen == path) {
            let at = index.min(order.len());
            order.insert(at, path.to_string());
            ops.push(json!({
                "op": "insert",
                "path": path_of(next),
                "index": index,
                "node": child,
            }));

            continue;
        }

        // As `order.indexOf(path, index)`: not found reads as the last slot,
        // and `order` is thrown away after the loop, as in the SDK.
        let found = order.get(index..).unwrap_or(&[]).iter().position(|seen| seen == path);
        let at = found.map_or(order.len().saturating_sub(1), |found| index + found);

        if at < order.len() {
            order.remove(at);
        }

        let at = index.min(order.len());
        order.insert(at, path.to_string());
        ops.push(json!({"op": "move", "path": path, "index": index, "node": {}}));
    }

    Some(ChildOps { patches: ops, before })
}

fn shallow_of(next: &Json) -> Json {
    let mut own = next.as_object().cloned().unwrap_or_default();

    own.remove("children");

    Json::Object(own)
}

fn diff_node(previous: &Json, next: &Json, patches: &mut Vec<Json>) {
    let own_changed = !same_own_props(previous, next);
    let same_paths = same_child_paths(previous, next);
    let edits = if same_paths { None } else { keyed_child_ops(previous, next) };

    if !same_paths && edits.is_none() {
        patches.push(json!({"path": path_of(next), "node": next}));

        return;
    }

    if own_changed {
        patches.push(json!({"path": path_of(next), "node": shallow_of(next), "shallow": true}));
    }

    if let Some(edits) = &edits {
        patches.extend(edits.patches.iter().cloned());
    }

    let next_children = children_of(next);
    let before_children = children_of(previous);

    for (index, child) in next_children.iter().enumerate() {
        let path = path_of(child);
        let at = match &edits {
            Some(edits) => edits.before.iter().find(|(seen, _)| seen == path).map(|(_, at)| *at),
            None => Some(index),
        };

        if let Some(at) = at {
            if let Some(before) = before_children.get(at) {
                diff_node(before, child, patches);
            }
        }
    }
}

fn diff_trees(previous: &Json, next: &Json) -> Option<Vec<Json>> {
    let (previous, next) = (previous.as_array()?, next.as_array()?);

    if previous.len() != next.len() {
        return None;
    }

    let mut patches = Vec::new();

    for (before, after) in previous.iter().zip(next.iter()) {
        if path_of(before) != path_of(after) {
            return None;
        }

        diff_node(before, after, &mut patches);
    }

    Some(patches)
}

/// The whole render: walk the app's nodes into text, diff against the tree
/// the window's previous call left, and answer with the patch text — or the
/// full tree when nothing can be matched. The parsed next tree stays as that
/// window's cache.
pub fn render<'js>(ctx: &Ctx<'js>, label: &str, nodes: &Value<'js>) -> Option<(String, String)> {
    let Some(roots) = nodes.as_array() else { return None };

    let roots: Vec<Value<'js>> = roots.iter::<Value<'js>>().collect::<Result<Vec<_>, _>>().ok()?;

    let fields = Fields::new(ctx);
    let mut text = String::from("[");

    for (index, root) in roots.iter().enumerate() {
        if index > 0 {
            text.push(',');
        }

        write_node(ctx, root, &fields, "", None, index, 0, &mut text)?;
    }

    text.push(']');

    // The cache and the diff read the parsed text: a serde parse of the walk's
    // own output costs far less than building a second graph while walking.
    // Its one gap is a lone surrogate, which the host's JSON takes and strict
    // serde does not: that text goes out as a full tree, and the cache drops
    // so the next render cannot diff against a stale one.
    let next: Json = match serde_json::from_str(&text) {
        Ok(next) => next,
        Err(_) => {
            PREVIOUS.lock().expect("the render cache locks").remove(label);

            return Some((String::from("full"), text));
        }
    };

    let mut cache = PREVIOUS.lock().expect("the render cache locks");

    // The diff borrows the cached tree in place: a render must not clone the
    // whole previous tree just to compare it.
    let (kind, out) = match cache.get(label).and_then(|previous| diff_trees(previous, &next)) {
        Some(patches) => {
            let patch_text = serde_json::to_string(&patches).ok()?;

            if patch_text == "[]" {
                ("none", String::new())
            } else {
                ("patch", patch_text)
            }
        }
        None => ("full", text),
    };

    cache.insert(label.to_string(), next);

    Some((kind.to_string(), out))
}

