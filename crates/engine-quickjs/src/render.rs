//! The render path: the app hands over its `UiNode` tree, and this walks it
//! once — reading the engine's values in place — into the serialized JSON text
//! the host reads. The previous text stays parsed in Rust, so a rerender is
//! walk, diff, patch text: no serialized tree is ever built in JS.

use std::sync::Mutex;

use rquickjs::{Ctx, Value};
use serde_json::{json, Map, Value as Json};
use std::collections::HashMap;

const MAX_DEPTH: usize = 64;

/// The parsed tree each window's previous render ended at, by label.
static PREVIOUS: std::sync::LazyLock<Mutex<HashMap<String, Json>>> =
    std::sync::LazyLock::new(|| Mutex::new(HashMap::new()));


/// The field names, interned once per walk, so reading a node never
/// materializes a key string.
struct Names<'js> {
    id: Value<'js>,
    type_: Value<'js>,
    props: Value<'js>,
    children: Value<'js>,
    slots: Value<'js>,
    events: Value<'js>,
}

impl<'js> Names<'js> {
    fn new(ctx: &Ctx<'js>) -> rquickjs::Result<Self> {
        let name = |text: &str| -> rquickjs::Result<Value<'js>> {
            Ok(rquickjs::String::from_str(ctx.clone(), text)?.into_value())
        };

        Ok(Self {
            id: name("id")?,
            type_: name("type")?,
            props: name("props")?,
            children: name("children")?,
            slots: name("slots")?,
            events: name("events")?,
        })
    }

    fn is(&self, key: &Value<'js>, name: &Value<'js>) -> bool {
        key.strict_eq(name)
    }
}

/// A prop value that JSON would drop: a function, a symbol, `undefined`.
fn dropped(value: &Value<'_>) -> bool {
    matches!(
        value.type_of(),
        rquickjs::Type::Undefined | rquickjs::Type::Function | rquickjs::Type::Symbol | rquickjs::Type::Constructor
    )
}

/// `%` and `/` are escaped, so a key holding either stays one segment.
fn segment(text: &str) -> String {
    text.replace('%', "%25").replace('/', "%2F")
}

struct ReadNode<'js> {
    id: f64,
    type_text: String,
    props_entries: Vec<(String, Value<'js>)>,
    children: Option<Value<'js>>,
    slots: Option<Vec<String>>,
    events: Option<Vec<String>>,
    key: Option<String>,
    item_keys: Option<Vec<String>>,
}

/// One pass over the node's own entries; the values stay where they live.
fn read_node<'js>(names: &Names<'js>, node: &Value<'js>) -> ReadNode<'js> {
    let mut out = ReadNode {
        id: 0f64,
        type_text: String::new(),
        props_entries: Vec::new(),
        children: None,
        slots: None,
        events: None,
        key: None,
        item_keys: None,
    };

    let Some(object) = node.as_object() else {
        return out;
    };

    for entry in object.props::<Value<'js>, Value<'js>>() {
        let Ok((key, item)) = entry else { continue };

        if names.is(&key, &names.id) {
            out.id = item.as_number().unwrap_or(0f64);
        } else if names.is(&key, &names.type_) {
            out.type_text = item.as_string().and_then(|text| text.to_string().ok()).unwrap_or_default();
        } else if names.is(&key, &names.children) {
            out.children = Some(item);
        } else if names.is(&key, &names.slots) {
            out.slots = item
                .as_array()
                .and_then(|array| {
                    array
                        .iter::<Value<'js>>()
                        .collect::<Result<Vec<_>, _>>()
                        .ok()
                        .map(|items| {
                            items
                                .iter()
                                .filter_map(|slot| slot.as_string().and_then(|text| text.to_string().ok()))
                                .collect()
                        })
                });
        } else if names.is(&key, &names.events) {
            out.events = item.as_array().and_then(|array| {
                array
                    .iter::<Value<'js>>()
                    .collect::<Result<Vec<_>, _>>()
                    .ok()
                    .map(|items| {
                        items
                            .iter()
                            .filter_map(|event| event.as_string().and_then(|text| text.to_string().ok()))
                            .collect()
                    })
            });
        } else if names.is(&key, &names.props) {
            let Some(props) = item.as_object() else { continue };

            for entry in props.props::<String, Value<'js>>() {
                let Ok((name, value)) = entry else { continue };

                if name == "key" && !dropped(&value) {
                    out.key = value.as_string().and_then(|text| text.to_string().ok());
                }

                if name == "itemKeys" {
                    out.item_keys = value.as_array().and_then(|array| {
                        array
                            .iter::<Value<'js>>()
                            .collect::<Result<Vec<_>, _>>()
                            .ok()
                            .map(|items| items.iter().map(key_text).collect())
                    });
                }

                out.props_entries.push((name, value));
            }
        }
    }

    out
}

fn format_number(number: f64) -> String {
    if number.is_nan() || number.is_infinite() {
        return String::from("null");
    }

    if number.fract() == 0.0 && number.abs() < 1e21 {
        return format!("{}", number as i64);
    }

    format!("{}", number)
}

/// An item key as its segment would read: strings stay, numbers print whole.
fn key_text(value: &Value<'_>) -> String {
    if let Some(text) = value.as_string().and_then(|text| text.to_string().ok()) {
        return text;
    }

    if let Some(number) = value.as_number() {
        return format_number(number);
    }

    String::new()
}

/// The segment of one child: its own explicit key wins, then the item keys of
/// a list or virtual rows, then the parent's slots, then the index. `%` and
/// `/` in a key stay one segment, as the SDK's `segmentOf` does.
fn child_segment<'js>(parent: &ReadNode<'js>, child: &ReadNode<'js>, index: usize) -> String {
    if let Some(key) = &child.key {
        return segment(key);
    }

    let is_items = parent.type_text == "list" || parent.type_text == "virtualRows";

    if is_items {
        if let Some(keys) = &parent.item_keys {
            if let Some(key) = keys.get(index) {
                if !key.is_empty() {
                    return segment(key);
                }
            }

            return index.to_string();
        }
    }

    if let Some(slots) = &parent.slots {
        if let Some(slot) = slots.get(index) {
            return segment(slot);
        }
    }

    index.to_string()
}

/// The node's serialized text; nothing else is built.
fn write_node<'js>(
    names: &Names<'js>,
    node: &Value<'js>,
    parent_path: &str,
    parent: Option<&ReadNode<'js>>,
    index: usize,
    depth: usize,
    text: &mut String,
) -> Option<()> {
    if depth > MAX_DEPTH {
        return None;
    }

    let object = node.as_object()?;

    let mut read = ReadNode {
        id: 0f64,
        type_text: String::new(),
        props_entries: Vec::new(),
        children: None,
        slots: None,
        events: None,
        key: None,
        item_keys: None,
    };

    // The props' text is built while their entries pass, and the header waits
    // for it, because `id` and `type` may sit anywhere in the object.
    let mut props_text = String::new();
    let mut first = true;

    for entry in object.props::<Value<'js>, Value<'js>>() {
        let Ok((key, item)) = entry else { continue };

        if names.is(&key, &names.id) {
            read.id = item.as_number().unwrap_or(0f64);
        } else if names.is(&key, &names.type_) {
            read.type_text = item.as_string().and_then(|text| text.to_string().ok()).unwrap_or_default();
        } else if names.is(&key, &names.children) {
            read.children = Some(item);
        } else if names.is(&key, &names.slots) {
            read.slots = item.as_array().and_then(|array| {
                array
                    .iter::<Value<'js>>()
                    .collect::<Result<Vec<_>, _>>()
                    .ok()
                    .map(|items| {
                        items
                            .iter()
                            .filter_map(|slot| slot.as_string().and_then(|text| text.to_string().ok()))
                            .collect()
                    })
            });
        } else if names.is(&key, &names.events) {
            read.events = item.as_array().and_then(|array| {
                array
                    .iter::<Value<'js>>()
                    .collect::<Result<Vec<_>, _>>()
                    .ok()
                    .map(|items| {
                        items
                            .iter()
                            .filter_map(|event| event.as_string().and_then(|text| text.to_string().ok()))
                            .collect()
                    })
            });
        } else if names.is(&key, &names.props) {
            let Some(props) = item.as_object() else { continue };

            for entry in props.props::<Value<'js>, Value<'js>>() {
                let Ok((key, value)) = entry else { continue };

                let name = key.as_string().and_then(|text| text.to_string().ok());

                if name.as_deref() == Some("key") && !dropped(&value) {
                    read.key = value.as_string().and_then(|text| text.to_string().ok());
                }

                if name.as_deref() == Some("itemKeys") {
                    read.item_keys = value.as_array().and_then(|array| {
                        array
                            .iter::<Value<'js>>()
                            .collect::<Result<Vec<_>, _>>()
                            .ok()
                            .map(|items| items.iter().map(key_text).collect())
                    });
                }

                if dropped(&value) {
                    continue;
                }

                if !first {
                    props_text.push(',');
                }

                first = false;
                push_escaped(&name.unwrap_or_default(), &mut props_text);
                props_text.push(':');
                value_json(&value, depth + 1, &mut props_text);
            }
        }
    }

    // A root takes its own key or the index; a node under a parent may also
    // take the parent's item keys or slots.
    let segment = match parent {
        None => read.key.as_ref().map(|key| segment(key)).unwrap_or_else(|| index.to_string()),
        Some(parent) => child_segment(parent, &read, index),
    };

    let path = format!("{parent_path}/{segment}");

    text.push_str("{\"id\":");
    push_number(read.id, text);
    text.push_str(",\"type\":");
    push_escaped(&read.type_text, text);
    text.push_str(",\"props\":{");
    text.push_str(&props_text);
    text.push_str("},\"path\":");
    push_escaped(&path, text);

    if let Some(children_value) = &read.children {
        let Some(array) = children_value.as_array() else { return None };

        text.push_str(",\"children\":[");

        for (index, child) in array.iter::<Value<'js>>().enumerate() {
            let Ok(child) = child else { return None };

            if index > 0 {
                text.push(',');
            }

            write_node(names, &child, &path, Some(&read), index, depth + 1, text)?;
        }

        text.push(']');
    }

    if let Some(events) = &read.events {
        text.push_str(",\"events\":[");

        for (index, event) in events.iter().enumerate() {
            if index > 0 {
                text.push(',');
            }

            push_escaped(event, text);
        }

        text.push(']');
    }

    text.push('}');

    Some(())
}

/// The text of a JSON string, escaped as it is written: no copy in between.
fn push_escaped(text: &str, out: &mut String) {
    out.push('"');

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

    out.push('"');
}

fn push_number(number: f64, out: &mut String) {
    if number.is_nan() || number.is_infinite() {
        out.push_str("null");
    } else if number.fract() == 0.0 && number.abs() < 1e21 {
        out.push_str(&format!("{}", number as i64));
    } else {
        out.push_str(&format!("{}", number));
    }
}

/// An id is a whole number; the host and the text read it without a fraction.
fn whole_number(number: f64) -> Json {
    if number.fract() == 0.0 && number.abs() < 1e21 {
        Json::from(number as i64)
    } else {
        Json::from(number)
    }
}

/// A value as `JSON.stringify` would write it.
fn value_json<'js>(value: &Value<'js>, depth: usize, out: &mut String) {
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

    if let Some(text) = value.as_string() {
        match text.to_string() {
            Ok(text) => push_escaped(&text, out),
            Err(_) => out.push_str("null"),
        }

        return;
    }

    if let Some(array) = value.as_array() {
        out.push('[');

        for (index, item) in array.iter::<Value<'js>>().enumerate() {
            if index > 0 {
                out.push(',');
            }

            match item {
                Ok(item) => value_json(&item, depth + 1, out),
                Err(_) => out.push_str("null"),
            }
        }

        out.push(']');

        return;
    }

    if let Some(object) = value.as_object() {
        out.push('{');

        let mut first = true;

        for entry in object.props::<String, Value<'js>>() {
            let Ok((key, value)) = entry else { continue };

            if dropped(&value) {
                continue;
            }

            if !first {
                out.push(',');
            }

            first = false;
            push_escaped(&key, out);
            out.push(':');
            value_json(&value, depth + 1, out);
        }

        out.push('}');

        return;
    }

    out.push_str("null");
}

fn json_string(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);

    out.push('"');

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

    out.push('"');

    out
}

// The diff over the parsed trees. `sameOwnProps` collapses to one deep
// equality here, because both sides carry only what `JSON.stringify` would
// keep: the writer already dropped `undefined` and functions.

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
    let len = |value: Option<&Json>| value.and_then(|value| value.as_array()).map(|array| array.len());

    let (a, b) = (len(a), len(b));

    match (a, b) {
        (None, None) => true,
        (Some(0), None) | (None, Some(0)) => true,
        (Some(_), None) | (None, Some(_)) => false,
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
    let after: Vec<&str> = after_children.iter().map(path_of).collect();

    let in_after = |path: &str| after.iter().any(|seen| *seen == path);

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
        let at = order[index..]
            .iter()
            .position(|seen| seen == path)
            .map_or(order.len() - 1, |found| index + found);

        order.remove(at);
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
    let names = Names::new(ctx).ok()?;

    let roots = nodes.as_array()?;
    let roots: Vec<Value<'js>> = roots.iter::<Value<'js>>().collect::<Result<Vec<_>, _>>().ok()?;

    let mut text = String::from("[");

    for (index, root) in roots.iter().enumerate() {
        let mut root_out = String::new();

        write_node(&names, root, "", None, index, 0, &mut root_out)?;

        if index > 0 {
            text.push(',');
        }

        text.push_str(&root_out);
    }

    text.push(']');

    // The cache and the diff read the parsed text: a serde parse of the walk's
    // own output costs far less than building a second graph while walking.
    let next: Json = serde_json::from_str(&text).ok()?;

    let previous = PREVIOUS.lock().expect("the render cache locks").get(label).cloned();

    let (kind, out) = match previous.as_ref().and_then(|previous| diff_trees(previous, &next)) {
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

    PREVIOUS
        .lock()
        .expect("the render cache locks")
        .insert(label.to_string(), next);

    Some((kind.to_string(), out))
}
