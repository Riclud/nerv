//! The UI-tree diff: the patch math of a Pulsar rerender, in Rust. The trees
//! arrive as the engine's own values — no JSON on the way — and the patches go
//! back the same way, shaped exactly like the SDK's `UiPatch`.

use nerv_engine::{OpError, Value};

type Entries = Vec<(String, Value)>;

fn entries(value: &Value) -> &Entries {
    const NONE: &Entries = &Vec::new();

    match value {
        Value::Object(entries) => entries,
        _ => NONE,
    }
}

fn field<'a>(entries: &'a Entries, name: &str) -> Option<&'a Value> {
    entries
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value)
}

fn path_of(value: &Value) -> &str {
    match field(entries(value), "path") {
        Some(Value::String(path)) => path,
        _ => "",
    }
}

fn children_of(value: &Value) -> &[Value] {
    match field(entries(value), "children") {
        Some(Value::Array(children)) => children,
        _ => &[],
    }
}

fn props_of(value: &Value) -> &Entries {
    const NONE: &Entries = &Vec::new();

    match field(entries(value), "props") {
        Some(Value::Object(props)) => props,
        _ => NONE,
    }
}

fn events_of(value: &Value) -> Option<&[Value]> {
    match field(entries(value), "events") {
        Some(Value::Array(events)) => Some(events),
        _ => None,
    }
}

/// `Object.is`: NaN equals NaN, and zero does not equal minus zero.
fn is_same(left: &Value, right: &Value) -> bool {
    match (left, right) {
        (Value::Number(x), Value::Number(y)) => {
            x.to_bits() == y.to_bits() || (x.is_nan() && y.is_nan())
        }
        _ => left == right,
    }
}

/// The `JSON.stringify` fallback of `sameOwnProps`: equal while the entries
/// JSON drops are skipped, in objects and arrays alike, and everything it
/// writes as null reads as null.
fn json_same(left: &Value, right: &Value) -> bool {
    let nullish = |value: &Value| {
        matches!(value, Value::Undefined | Value::Null)
            || matches!(value, Value::Number(n) if n.is_nan() || n.is_infinite())
    };

    if nullish(left) || nullish(right) {
        return nullish(left) && nullish(right);
    }

    match (left, right) {
        (Value::Number(x), Value::Number(y)) => {
            x.to_bits() == y.to_bits() || (x.abs() == 0.0 && y.abs() == 0.0)
        }
        (Value::Array(a), Value::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(x, y)| json_same(x, y))
        }
        (Value::Object(a), Value::Object(b)) => same_entries_ignoring_undefined(a, b),
        (Value::Bytes(bytes), Value::Object(entries))
        | (Value::Object(entries), Value::Bytes(bytes)) => bytes_same_as_entries(bytes, entries),
        _ => left == right,
    }
}

/// A typed array vs an object as `JSON.stringify` sees them: the bytes become
/// the index entries `{"0":…,"1":…}`, so an index-keyed object is the same.
fn bytes_same_as_entries(bytes: &[u8], entries: &Entries) -> bool {
    let mut live = entries
        .iter()
        .filter(|(_, value)| !matches!(value, Value::Undefined));

    for (index, byte) in bytes.iter().enumerate() {
        let Some((key, value)) = live.next() else {
            return false;
        };

        if key != &index.to_string() {
            return false;
        }

        if !json_same(&Value::Number(f64::from(*byte)), value) {
            return false;
        }
    }

    live.next().is_none()
}

/// Deep equality of two prop maps the way `JSON.stringify` sees them: the
/// entries it drops are skipped, and the rest compare in order, as the text
/// is ordered.
fn same_entries_ignoring_undefined(a: &Entries, b: &Entries) -> bool {
    let mut a = a.iter().filter(|(_, v)| !matches!(v, Value::Undefined));
    let mut b = b.iter().filter(|(_, v)| !matches!(v, Value::Undefined));

    loop {
        match (a.next(), b.next()) {
            (None, None) => return true,
            (Some((key, value)), Some((other, item))) => {
                if key != other || !json_same(value, item) {
                    return false;
                }
            }
            _ => return false,
        }
    }
}

fn same_events(a: Option<&[Value]>, b: Option<&[Value]>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x == y),
        (None, Some(b)) => b.is_empty(),
        (Some(a), None) => a.is_empty(),
    }
}

fn same_own_props(previous: &Value, next: &Value) -> bool {
    if field(entries(previous), "type") != field(entries(next), "type") {
        return false;
    }

    if !same_events(events_of(previous), events_of(next)) {
        return false;
    }

    let (a, b) = (props_of(previous), props_of(next));

    if a.len() == b.len()
        && a.iter()
            .all(|(key, value)| b.iter().any(|(k2, v2)| k2 == key && is_same(value, v2)))
    {
        return true;
    }

    same_entries_ignoring_undefined(a, b)
}

fn same_child_paths(previous: &Value, next: &Value) -> bool {
    let (a, b) = (children_of(previous), children_of(next));

    if a.len() != b.len() {
        return false;
    }

    a.iter().zip(b).all(|(x, y)| path_of(x) == path_of(y))
}

struct ChildOps {
    ops: Vec<Value>,
    /// A path of `previous`'s children and where it sits there.
    before: Vec<(String, usize)>,
}

fn children_by_path(children: &[Value]) -> Option<Vec<(String, usize)>> {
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
fn keyed_child_ops(previous: &Value, next: &Value) -> Option<ChildOps> {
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
            ops.push(remove_patch(path));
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
            ops.push(insert_patch(path_of(next), index, child));

            continue;
        }

        // As `order.indexOf(path, index)`: not found reads as the last slot,
        // and `order` is thrown away after the loop, as in the SDK.
        let found = order
            .get(index..)
            .unwrap_or(&[])
            .iter()
            .position(|seen| seen == path);
        let at = found.map_or(order.len().saturating_sub(1), |found| index + found);

        if at < order.len() {
            order.remove(at);
        }

        let at = index.min(order.len());
        order.insert(at, path.to_string());
        ops.push(move_patch(path, index));
    }

    Some(ChildOps { ops, before })
}

fn remove_patch(path: &str) -> Value {
    Value::Object(vec![
        ("op".into(), Value::String("remove".into())),
        ("path".into(), Value::String(path.into())),
        ("node".into(), Value::Object(Vec::new())),
    ])
}

fn insert_patch(parent: &str, index: usize, node: &Value) -> Value {
    Value::Object(vec![
        ("op".into(), Value::String("insert".into())),
        ("path".into(), Value::String(parent.into())),
        ("index".into(), Value::Number(index as f64)),
        ("node".into(), node.clone()),
    ])
}

fn move_patch(path: &str, index: usize) -> Value {
    Value::Object(vec![
        ("op".into(), Value::String("move".into())),
        ("path".into(), Value::String(path.into())),
        ("index".into(), Value::Number(index as f64)),
        ("node".into(), Value::Object(Vec::new())),
    ])
}

fn full_patch(next: &Value) -> Value {
    Value::Object(vec![
        ("path".into(), Value::String(path_of(next).into())),
        ("node".into(), next.clone()),
    ])
}

fn shallow_patch(next: &Value) -> Value {
    let own: Entries = entries(next)
        .iter()
        .filter(|(key, _)| key != "children")
        .cloned()
        .collect();

    Value::Object(vec![
        ("path".into(), Value::String(path_of(next).into())),
        ("node".into(), Value::Object(own)),
        ("shallow".into(), Value::Bool(true)),
    ])
}

fn lookup(map: &[(String, usize)], path: &str) -> Option<usize> {
    map.iter()
        .find(|(seen, _)| seen == path)
        .map(|(_, index)| *index)
}

fn diff_node(previous: &Value, next: &Value, patches: &mut Vec<Value>) {
    let own_changed = !same_own_props(previous, next);
    let same_paths = same_child_paths(previous, next);
    let edits = if same_paths {
        None
    } else {
        keyed_child_ops(previous, next)
    };

    if !same_paths && edits.is_none() {
        patches.push(full_patch(next));

        return;
    }

    if own_changed {
        patches.push(shallow_patch(next));
    }

    if let Some(edits) = &edits {
        patches.extend(edits.ops.iter().cloned());
    }

    for (index, child) in children_of(next).iter().enumerate() {
        let path = path_of(child);
        let at = match &edits {
            Some(edits) => lookup(&edits.before, path),
            None => Some(index),
        };

        if let Some(at) = at {
            if let Some(before) = children_of(previous).get(at) {
                diff_node(before, child, patches);
            }
        }
    }
}

/// The tree the previous diff ended at, kept so the next rerender does not
/// cross the boundary twice. One app renders on one thread; the mutex is for
/// the worker that may share the process.
static PREVIOUS: std::sync::Mutex<Option<Value>> = std::sync::Mutex::new(None);

fn store(next: Value) {
    *PREVIOUS.lock().expect("the ui cache locks") = Some(next);
}

/// The patches that turn `previous` into `next`, or null when the trees
/// cannot be matched (a top path differs, or the roots changed shape).
/// `next` stays as the cache for the next rerender.
pub fn diff(previous: Value, next: Value) -> Result<Value, OpError> {
    let patches = match (&previous, &next) {
        (Value::Array(a), Value::Array(b))
            if a.len() == b.len()
                && a.iter()
                    .zip(b)
                    .all(|(before, after)| path_of(before) == path_of(after)) =>
        {
            let mut patches = Vec::new();

            for (before, after) in a.iter().zip(b) {
                diff_node(before, after, &mut patches);
            }

            Some(patches)
        }
        _ => None,
    };

    store(next);

    match patches {
        Some(patches) => Ok(Value::Array(patches)),
        None => Ok(Value::Null),
    }
}

/// Diff against the tree the previous call left behind: the JS side says the
/// `previous` it would pass is the very object this cache holds. Without it
/// (a first call, or another window) the caller falls back to `ui.diff`.
pub fn diff_cached(next: Value) -> Result<Value, OpError> {
    let previous = PREVIOUS.lock().expect("the ui cache locks").take();

    let Some(previous) = previous else {
        return Err(OpError::new("ESTALE", "ESTALE: no cached ui tree"));
    };

    let (prev_roots, next_roots) = match (&previous, &next) {
        (Value::Array(a), Value::Array(b)) => (a, b),
        _ => {
            store(next);

            return Ok(Value::Null);
        }
    };

    if prev_roots.len() != next_roots.len() {
        store(next);

        return Ok(Value::Null);
    }

    let mut patches = Vec::new();

    for (before, after) in prev_roots.iter().zip(next_roots) {
        if path_of(before) != path_of(after) {
            store(next);

            return Ok(Value::Null);
        }

        diff_node(before, after, &mut patches);
    }

    store(next);

    Ok(Value::Array(patches))
}
