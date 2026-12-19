//! The UI-tree diff read straight from the engine's values: no conversion to
//! an intermediate graph, no cache — both trees are alive in JS during the
//! call, and the patches go out as the JSON text the host reads. The math
//! mirrors the SDK's `diffUiTrees`, and the text matches what
//! `JSON.stringify` would send.

use rquickjs::{Ctx, Value};

use crate::jsnum::format_number;
use crate::json::{json_bytes, push_json_bytes, wtf8};

const MAX_DEPTH: usize = 64;

/// The five field names, interned once per diff, so reading a node never
/// materializes a key string.
struct Names<'js> {
    path: Value<'js>,
    type_: Value<'js>,
    events: Value<'js>,
    children: Value<'js>,
    id: Value<'js>,
}

impl<'js> Names<'js> {
    fn new(ctx: &Ctx<'js>) -> rquickjs::Result<Self> {
        let name = |text: &str| -> rquickjs::Result<Value<'js>> {
            Ok(rquickjs::String::from_str(ctx.clone(), text)?.into_value())
        };

        Ok(Self {
            path: name("path")?,
            type_: name("type")?,
            events: name("events")?,
            children: name("children")?,
            id: name("id")?,
        })
    }

    fn is(&self, key: &Value<'js>, name: &Value<'js>) -> bool {
        key.strict_eq(name)
    }
}

/// One node read in a single pass over its entries. The fields stay as engine
/// values; strings are only materialized for the patch text.
struct NodeView<'js> {
    path: Option<Value<'js>>,
    type_: Option<Value<'js>>,
    events: Option<Value<'js>>,
    children: Option<Value<'js>>,
    props: Vec<(Value<'js>, Value<'js>)>,
}

fn view<'js>(names: &Names<'js>, value: &Value<'js>) -> NodeView<'js> {
    let mut out = NodeView {
        path: None,
        type_: None,
        events: None,
        children: None,
        props: Vec::new(),
    };

    let Some(object) = value.as_object() else {
        return out;
    };

    for entry in object.props::<Value<'js>, Value<'js>>() {
        let Ok((key, item)) = entry else { continue };

        // `id` names a node within one render and is never compared: the SDK
        // diffs the props alone, and the ids change with every render.
        if names.is(&key, &names.path) {
            out.path = Some(item);
        } else if names.is(&key, &names.type_) {
            out.type_ = Some(item);
        } else if names.is(&key, &names.events) {
            out.events = Some(item);
        } else if names.is(&key, &names.children) {
            out.children = Some(item);
        } else if !names.is(&key, &names.id) {
            out.props.push((key, item));
        }
    }

    out
}

fn children_of<'js>(view: &NodeView<'js>) -> Vec<Value<'js>> {
    let Some(children) = view
        .children
        .as_ref()
        .and_then(|children| children.as_array())
    else {
        return Vec::new();
    };

    children
        .iter::<Value<'js>>()
        .collect::<Result<Vec<_>, _>>()
        .unwrap_or_default()
}

/// `Object.is`: NaN equals NaN, and zero does not equal minus zero.
fn is_same<'js>(left: &Value<'js>, right: &Value<'js>) -> bool {
    let dead = |value: &Value<'_>| value.as_number().is_some_and(f64::is_nan);

    if dead(left) && dead(right) {
        return true;
    }

    left.same_value(right)
}

/// The `JSON.stringify` fallback of `sameOwnProps`: equal while the entries
/// JSON drops are skipped, and everything it writes as null reads as null.
fn json_same<'js>(left: &Value<'js>, right: &Value<'js>, depth: usize) -> bool {
    if depth > MAX_DEPTH {
        return false;
    }

    let nullish = |value: &Value<'_>| {
        value.is_undefined()
            || value.is_null()
            || value.is_function()
            || value.is_symbol()
            || value
                .as_number()
                .is_some_and(|n| n.is_nan() || n.is_infinite())
    };

    if nullish(left) || nullish(right) {
        return nullish(left) && nullish(right);
    }

    if let (Some(a), Some(b)) = (left.as_array(), right.as_array()) {
        let a: Vec<Value> = a
            .iter::<Value>()
            .collect::<Result<Vec<_>, _>>()
            .unwrap_or_default();
        let b: Vec<Value> = b
            .iter::<Value>()
            .collect::<Result<Vec<_>, _>>()
            .unwrap_or_default();

        return a.len() == b.len()
            && a.iter()
                .zip(b.iter())
                .all(|(x, y)| json_same(x, y, depth + 1));
    }

    if let (Some(a), Some(b)) = (left.as_object(), right.as_object()) {
        let a: Vec<(Value, Value)> = a
            .props::<Value, Value>()
            .collect::<Result<Vec<_>, _>>()
            .unwrap_or_default();
        let b: Vec<(Value, Value)> = b
            .props::<Value, Value>()
            .collect::<Result<Vec<_>, _>>()
            .unwrap_or_default();

        return props_json_same(&a, &b, depth + 1);
    }

    left.strict_eq(right)
}

/// Deep equality of two prop maps the way `JSON.stringify` sees them: the
/// entries it drops are skipped, and the rest compare in order, as the text
/// is ordered.
fn props_json_same<'js>(
    a: &[(Value<'js>, Value<'js>)],
    b: &[(Value<'js>, Value<'js>)],
    depth: usize,
) -> bool {
    let dropped =
        |value: &Value<'_>| value.is_undefined() || value.is_function() || value.is_symbol();

    let mut a = a.iter().filter(|(_, v)| !dropped(v));
    let mut b = b.iter().filter(|(_, v)| !dropped(v));

    loop {
        match (a.next(), b.next()) {
            (None, None) => return true,
            (Some((key, value)), Some((other, item))) => {
                if !key.strict_eq(other) || !json_same(value, item, depth + 1) {
                    return false;
                }
            }
            _ => return false,
        }
    }
}

/// As the SDK's `sameEvents`: two missing or empty lists are equal, and a
/// missing list equals an empty one.
fn same_events<'js>(a: Option<&Value<'js>>, b: Option<&Value<'js>>) -> bool {
    let list = |value: &Value<'js>| {
        value.as_array().map(|array| {
            array
                .iter::<Value<'js>>()
                .collect::<Result<Vec<Value<'js>>, _>>()
                .unwrap_or_default()
        })
    };

    match (a.and_then(list), b.and_then(list)) {
        (None, None) => true,
        (Some(a), None) | (None, Some(a)) => a.is_empty(),
        (Some(a), Some(b)) => {
            a.len() == b.len() && a.iter().zip(b.iter()).all(|(x, y)| x.strict_eq(y))
        }
    }
}

fn same_own_props<'js>(previous: &NodeView<'js>, next: &NodeView<'js>) -> bool {
    if let (Some(a), Some(b)) = (&previous.type_, &next.type_) {
        if !a.strict_eq(b) {
            return false;
        }
    } else if previous.type_.is_some() != next.type_.is_some() {
        return false;
    }

    if !same_events(previous.events.as_ref(), next.events.as_ref()) {
        return false;
    }

    let (a, b) = (&previous.props, &next.props);

    if a.len() == b.len()
        && a.iter().all(|(key, value)| {
            b.iter()
                .any(|(k2, v2)| key.strict_eq(k2) && is_same(value, v2))
        })
    {
        return true;
    }

    props_json_same(a, b, 0)
}

fn same_child_paths<'js>(previous: &NodeView<'js>, next: &NodeView<'js>) -> bool {
    let (a, b) = (children_of(previous), children_of(next));

    if a.len() != b.len() {
        return false;
    }

    // As the paths are values, they compare without becoming strings.
    a.iter()
        .zip(b.iter())
        .all(|(x, y)| match (path_value(x), path_value(y)) {
            (Some(px), Some(py)) => px.strict_eq(&py),
            (None, None) => true,
            _ => false,
        })
}

fn path_value<'js>(value: &Value<'js>) -> Option<Value<'js>> {
    value
        .as_object()
        .and_then(|object| object.get::<&str, Value<'js>>("path").ok())
        .filter(|path| path.is_string())
}

fn path_of<'js>(value: &Value<'js>) -> Vec<u8> {
    value
        .as_object()
        .and_then(|object| object.get::<&str, Value<'js>>("path").ok())
        .and_then(|path| path.as_string().and_then(wtf8))
        .unwrap_or_default()
}

struct ChildOps {
    text: String,
    /// A path of `previous`'s children and where it sits there.
    before: Vec<(Vec<u8>, usize)>,
}

fn children_by_path<'js>(children: &[Value<'js>]) -> Option<Vec<(Vec<u8>, usize)>> {
    let mut by_path = Vec::with_capacity(children.len());

    for (index, child) in children.iter().enumerate() {
        let path = path_of(child);

        if by_path
            .iter()
            .any(|(seen, _): &(Vec<u8>, usize)| seen.as_slice() == path.as_slice())
        {
            return None;
        }

        by_path.push((path, index));
    }

    Some(by_path)
}

/// Insert, remove and move operations that turn the children of `previous`
/// into those of `next`; `None` when one whole node is cheaper than the edits.
fn keyed_child_ops<'js>(
    previous: &NodeView<'js>,
    next: &NodeView<'js>,
    next_value: &Value<'js>,
) -> Option<ChildOps> {
    let before_children = children_of(previous);
    let after_children = children_of(next);

    if before_children.is_empty() || after_children.is_empty() {
        return None;
    }

    let before = children_by_path(&before_children)?;
    let after = children_by_path(&after_children)?;

    let in_after = |path: &[u8]| after.iter().any(|(seen, _)| seen.as_slice() == path);

    // Past this many operations one full node is cheaper than the edits.
    let limit = std::cmp::max(16, after_children.len() >> 1);
    let mut ops = 0usize;
    let mut text = String::new();
    let mut order: Vec<Vec<u8>> = Vec::new();

    let mut push = |ops: usize, piece: &str| {
        if ops > 0 {
            text.push(',');
        }

        text.push_str(piece);
    };

    for child in &before_children {
        let path = path_of(child);

        if in_after(&path) {
            order.push(path);
        } else {
            push(
                ops,
                &format!(
                    "{{\"op\":\"remove\",\"path\":{},\"node\":{{}}}}",
                    json_bytes(&path)
                ),
            );
            ops += 1;
        }
    }

    if ops > limit {
        return None;
    }

    for (index, child) in after_children.iter().enumerate() {
        let path = path_of(child);

        if order.get(index).map(Vec::as_slice) == Some(path.as_slice()) {
            continue;
        }

        if ops > limit {
            return None;
        }

        if !before
            .iter()
            .any(|(seen, _)| seen.as_slice() == path.as_slice())
        {
            order.insert(index.min(order.len()), path.clone());

            let mut piece = format!(
                "{{\"op\":\"insert\",\"path\":{},\"index\":{},\"node\":",
                json_bytes(&path_of(next_value)),
                index
            );

            node_json(child, 0, &mut piece);
            piece.push('}');
            push(ops, &piece);
            ops += 1;

            continue;
        }

        // As `order.indexOf(path, index)`: not found reads as the last slot,
        // and `order` is thrown away after the loop, as in the SDK.
        let found = order
            .get(index..)
            .unwrap_or(&[])
            .iter()
            .position(|seen| seen == &path);
        let at = found.map_or(order.len().saturating_sub(1), |found| index + found);

        if at < order.len() {
            order.remove(at);
        }

        order.insert(index.min(order.len()), path.clone());

        push(
            ops,
            &format!(
                "{{\"op\":\"move\",\"path\":{},\"index\":{},\"node\":{{}}}}",
                json_bytes(&path),
                index
            ),
        );
        ops += 1;
    }

    Some(ChildOps { text, before })
}

/// The node as `JSON.stringify` would write it: an `undefined` prop is not
/// there at all, and `NaN` and the infinities read as null.
fn node_json<'js>(value: &Value<'js>, depth: usize, out: &mut String) {
    if depth > MAX_DEPTH {
        out.push_str("null");

        return;
    }

    // JSON writes nothing for these, and null inside an array.
    if value.is_undefined() || value.is_null() || value.is_function() || value.is_symbol() {
        out.push_str("null");

        return;
    }

    if let Some(flag) = value.as_bool() {
        out.push_str(if flag { "true" } else { "false" });

        return;
    }

    if let Some(number) = value.as_number() {
        if number.is_nan() || number.is_infinite() {
            out.push_str("null");
        } else {
            out.push_str(&format_number(number));
        }

        return;
    }

    if let Some(text) = value.as_string() {
        match wtf8(text) {
            Some(bytes) => push_json_bytes(&bytes, out),
            None => out.push_str("null"),
        }

        return;
    }

    if let Some(array) = value.as_array() {
        out.push('[');

        for (index, item) in array.iter::<Value>().enumerate() {
            if index > 0 {
                out.push(',');
            }

            match item {
                Ok(item) => node_json(&item, depth + 1, out),
                Err(_) => out.push_str("null"),
            }
        }

        out.push(']');

        return;
    }

    if let Some(object) = value.as_object() {
        out.push('{');

        let mut first = true;

        for entry in object.props::<rquickjs::String, Value>() {
            let Ok((key, item)) = entry else { continue };

            // JSON drops a value that has no representation.
            if item.is_undefined() || item.is_function() || item.is_symbol() {
                continue;
            }

            if !first {
                out.push(',');
            }

            first = false;

            match wtf8(&key) {
                Some(bytes) => push_json_bytes(&bytes, out),
                None => out.push_str("\"\""),
            }

            out.push(':');
            node_json(&item, depth + 1, out);
        }

        out.push('}');

        return;
    }

    out.push_str("null");
}

fn diff_node<'js>(
    names: &Names<'js>,
    previous: &NodeView<'js>,
    next: &NodeView<'js>,
    next_value: &Value<'js>,
    text: &mut String,
    first: &mut bool,
    depth: usize,
) {
    if depth > MAX_DEPTH {
        return;
    }

    let own_changed = !same_own_props(previous, next);
    let same_paths = same_child_paths(previous, next);
    let edits = if same_paths {
        None
    } else {
        keyed_child_ops(previous, next, next_value)
    };

    if !same_paths && edits.is_none() {
        if !*first {
            text.push(',');
        }

        *first = false;
        text.push_str(&format!(
            "{{\"path\":{},\"node\":",
            json_bytes(&path_of(next_value))
        ));
        node_json(next_value, depth, text);
        text.push('}');

        return;
    }

    if own_changed {
        if !*first {
            text.push(',');
        }

        *first = false;
        text.push_str(&format!(
            "{{\"path\":{},\"node\":{{",
            json_bytes(&path_of(next_value))
        ));

        if let Some(object) = next_value.as_object() {
            let mut entry_first = true;

            for entry in object.props::<rquickjs::String, Value>() {
                let Ok((key, item)) = entry else { continue };
                let key = wtf8(&key).unwrap_or_default();

                if key.as_slice() == b"children" || item.is_undefined() {
                    continue;
                }

                if !entry_first {
                    text.push(',');
                }

                entry_first = false;
                text.push_str(&json_bytes(&key));
                text.push(':');
                node_json(&item, depth + 1, text);
            }
        }

        text.push_str("},\"shallow\":true}");
    }

    if let Some(edits) = &edits {
        if !edits.text.is_empty() {
            if !*first {
                text.push(',');
            }

            *first = false;
            text.push_str(&edits.text);
        }
    }

    let next_children = children_of(next);
    let before_children = children_of(previous);

    for (index, child) in next_children.iter().enumerate() {
        let path = path_of(child);
        let at = match &edits {
            Some(edits) => edits
                .before
                .iter()
                .find(|(seen, _)| *seen == path)
                .map(|(_, at)| *at),
            None => Some(index),
        };

        if let Some(at) = at {
            if let Some(before_value) = before_children.get(at) {
                let before = view(names, before_value);
                let after = view(names, child);

                diff_node(names, &before, &after, child, text, first, depth + 1);
            }
        }
    }
}

/// The patches that turn `previous` into `next`, as the JSON text the host
/// reads; `None` when the trees cannot be matched. Both trees stay where they
/// are: the walk reads the engine's values in place.
pub fn diff_raw<'js>(ctx: &Ctx<'js>, previous: &Value<'js>, next: &Value<'js>) -> Option<String> {
    let names = Names::new(ctx).ok()?;

    let previous = previous.as_array()?;
    let next = next.as_array()?;

    let previous: Vec<Value<'js>> = previous
        .iter::<Value<'js>>()
        .collect::<Result<Vec<_>, _>>()
        .ok()?;
    let next: Vec<Value<'js>> = next
        .iter::<Value<'js>>()
        .collect::<Result<Vec<_>, _>>()
        .ok()?;

    if previous.len() != next.len() {
        return None;
    }

    let mut text = String::from("[");
    let mut first = true;

    for (before_value, after_value) in previous.iter().zip(next.iter()) {
        match (path_value(before_value), path_value(after_value)) {
            (Some(a), Some(b)) if a.strict_eq(&b) => {}
            _ => return None,
        }

        let before = view(&names, before_value);
        let after = view(&names, after_value);

        diff_node(
            &names,
            &before,
            &after,
            after_value,
            &mut text,
            &mut first,
            0,
        );
    }

    text.push(']');

    Some(text)
}
