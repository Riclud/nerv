//! The diff over NFB1 columns: the same patches the JSON path produces, read
//! from two flat buffers instead of two serde trees. See docs/optimization-plans.md,
//! project F.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

use serde_json::{Map, Value as Json, json};

use crate::render::shallow_of;
use crate::tree_buffer::{BufferError, PathTable, TreeBuffer, Value};

const MAX_DEPTH: usize = 64;

struct Mirror {
    data: Vec<u8>,
    paths: NodePaths,
    generation: u32,
}

static MIRRORS: LazyLock<Mutex<HashMap<String, Mirror>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

struct NodePaths {
    ids: Vec<u32>,
    table: PathTable,
}

impl NodePaths {
    fn build(buffer: &TreeBuffer<'_>) -> Result<Self, BufferError> {
        let mut table = PathTable::new();
        let mut ids = Vec::with_capacity(buffer.node_count() as usize);

        for node in 0..buffer.node_count() {
            ids.push(table.path(buffer, node)?);
        }

        Ok(Self { ids, table })
    }

    fn bytes(&self, node: u32) -> &[u8] {
        self.ids
            .get(node as usize)
            .and_then(|id| self.table.bytes(*id))
            .unwrap_or(&[])
    }
}

pub fn remember(label: &str, data: &[u8]) -> Result<(), BufferError> {
    let buffer = TreeBuffer::parse(data)?;
    let paths = NodePaths::build(&buffer)?;

    MIRRORS.lock().expect("the mirror registry locks").insert(
        label.to_string(),
        Mirror {
            data: data.to_vec(),
            paths,
            generation: buffer.generation(),
        },
    );

    Ok(())
}

pub fn forget(label: &str) {
    MIRRORS
        .lock()
        .expect("the mirror registry locks")
        .remove(label);
}

pub fn diff_cached(label: &str, data: &[u8]) -> Result<Option<String>, BufferError> {
    let next = TreeBuffer::parse(data)?;
    let next_paths = NodePaths::build(&next)?;
    let mut mirrors = MIRRORS.lock().expect("the mirror registry locks");

    let patches = match mirrors.get_mut(label) {
        Some(mirror) if mirror.generation <= next.generation() => {
            let previous = TreeBuffer::parse(&mirror.data)?;

            diff_parsed(&previous, &next, &mirror.paths, &next_paths)
        }
        Some(_) | None => None,
    };

    mirrors.insert(
        label.to_string(),
        Mirror {
            data: data.to_vec(),
            paths: next_paths,
            generation: next.generation(),
        },
    );

    Ok(patches.map(|patches| serde_json::to_string(&patches).unwrap_or_default()))
}

pub fn diff_buffers(previous: &TreeBuffer<'_>, next: &TreeBuffer<'_>) -> Option<Vec<Json>> {
    let previous_paths = NodePaths::build(previous).ok()?;
    let next_paths = NodePaths::build(next).ok()?;

    diff_parsed(previous, next, &previous_paths, &next_paths)
}

fn diff_parsed(
    previous: &TreeBuffer<'_>,
    next: &TreeBuffer<'_>,
    previous_paths: &NodePaths,
    next_paths: &NodePaths,
) -> Option<Vec<Json>> {
    let previous_roots = roots(previous);
    let next_roots = roots(next);

    if previous_roots.len() != next_roots.len() {
        return None;
    }

    let mut patches = Vec::new();

    for (before, after) in previous_roots.iter().zip(next_roots.iter()) {
        if previous_paths.bytes(*before) != next_paths.bytes(*after) {
            return None;
        }

        diff_node(
            previous,
            *before,
            next,
            *after,
            previous_paths,
            next_paths,
            &mut patches,
        );
    }

    Some(patches)
}

fn roots(buffer: &TreeBuffer<'_>) -> Vec<u32> {
    (0..buffer.node_count())
        .filter(|node| matches!(buffer.parent(*node), Ok(None)))
        .collect()
}

fn children(buffer: &TreeBuffer<'_>, node: u32) -> Vec<u32> {
    buffer
        .children(node)
        .map(|children| children.collect())
        .unwrap_or_default()
}

struct ChildOps {
    patches: Vec<Json>,
    before: HashMap<Vec<u8>, usize>,
}

fn diff_node(
    previous: &TreeBuffer<'_>,
    before: u32,
    next: &TreeBuffer<'_>,
    after: u32,
    previous_paths: &NodePaths,
    next_paths: &NodePaths,
    patches: &mut Vec<Json>,
) {
    let own_changed = !same_own_props(previous, before, next, after);
    let same_paths = same_child_paths(previous, before, next, after, previous_paths, next_paths);
    let edits = if same_paths {
        None
    } else {
        keyed_child_ops(previous, next, previous_paths, next_paths, before, after)
    };

    if !same_paths && edits.is_none() {
        patches.push(json!({
            "path": path_text(next_paths, after),
            "node": node_json(next, after, next_paths),
        }));

        return;
    }

    if own_changed {
        patches.push(json!({
            "path": path_text(next_paths, after),
            "node": shallow_json(next, after, next_paths),
            "shallow": true,
        }));
    }

    if let Some(edits) = &edits {
        patches.extend(edits.patches.iter().cloned());
    }

    let next_children = children(next, after);
    let before_children = children(previous, before);

    for (index, child) in next_children.iter().enumerate() {
        let path = next_paths.bytes(*child);
        let at = match &edits {
            Some(edits) => edits.before.get(path).copied(),
            None => Some(index),
        };

        if let Some(at) = at {
            if let Some(before_child) = before_children.get(at) {
                diff_node(
                    previous,
                    *before_child,
                    next,
                    *child,
                    previous_paths,
                    next_paths,
                    patches,
                );
            }
        }
    }
}

fn child_paths(paths: &NodePaths, children: &[u32]) -> Option<HashMap<Vec<u8>, usize>> {
    let mut by_path = HashMap::with_capacity(children.len());

    for (index, child) in children.iter().enumerate() {
        if by_path
            .insert(paths.bytes(*child).to_vec(), index)
            .is_some()
        {
            return None;
        }
    }

    Some(by_path)
}

fn keyed_child_ops(
    previous: &TreeBuffer<'_>,
    next: &TreeBuffer<'_>,
    previous_paths: &NodePaths,
    next_paths: &NodePaths,
    before: u32,
    after: u32,
) -> Option<ChildOps> {
    let before_children = children(previous, before);
    let after_children = children(next, after);

    if before_children.is_empty() || after_children.is_empty() {
        return None;
    }

    let before_at = child_paths(previous_paths, &before_children)?;
    let after_at = child_paths(next_paths, &after_children)?;

    let limit = usize::max(16, after_children.len() >> 1);
    let mut ops = Vec::new();
    let mut order: Vec<Vec<u8>> = Vec::new();

    for child in &before_children {
        let path = previous_paths.bytes(*child);

        if after_at.contains_key(path) {
            order.push(path.to_vec());
        } else {
            ops.push(json!({
                "op": "remove",
                "path": path_text(previous_paths, *child),
                "node": {},
            }));
        }
    }

    if ops.len() > limit {
        return None;
    }

    for (index, child) in after_children.iter().enumerate() {
        let path = next_paths.bytes(*child);

        if order.get(index).map(Vec::as_slice) == Some(path) {
            continue;
        }

        if ops.len() > limit {
            return None;
        }

        if !before_at.contains_key(path) {
            let at = index.min(order.len());

            order.insert(at, path.to_vec());
            ops.push(json!({
                "op": "insert",
                "path": path_text(next_paths, after),
                "index": index,
                "node": node_json(next, *child, next_paths),
            }));

            continue;
        }

        let found = order
            .get(index..)
            .unwrap_or(&[])
            .iter()
            .position(|seen| seen.as_slice() == path);
        let at = found.map_or(order.len().saturating_sub(1), |found| index + found);

        if at < order.len() {
            order.remove(at);
        }

        let at = index.min(order.len());

        order.insert(at, path.to_vec());
        ops.push(json!({
            "op": "move",
            "path": path_text(next_paths, *child),
            "index": index,
            "node": {},
        }));
    }

    Some(ChildOps {
        patches: ops,
        before: before_at,
    })
}

fn same_child_paths(
    previous: &TreeBuffer<'_>,
    before: u32,
    next: &TreeBuffer<'_>,
    after: u32,
    previous_paths: &NodePaths,
    next_paths: &NodePaths,
) -> bool {
    let a = children(previous, before);
    let b = children(next, after);

    a.len() == b.len()
        && a.iter()
            .zip(b.iter())
            .all(|(x, y)| previous_paths.bytes(*x) == next_paths.bytes(*y))
}

fn same_events(previous: &TreeBuffer<'_>, before: u32, next: &TreeBuffer<'_>, after: u32) -> bool {
    let a: Vec<u32> = previous
        .events(before)
        .map(Iterator::collect)
        .unwrap_or_default();
    let b: Vec<u32> = next
        .events(after)
        .map(Iterator::collect)
        .unwrap_or_default();

    if a.len() != b.len() {
        return false;
    }

    a.iter()
        .zip(b.iter())
        .all(|(x, y)| string_same(previous, *x, next, *y))
}

fn same_own_props(
    previous: &TreeBuffer<'_>,
    before: u32,
    next: &TreeBuffer<'_>,
    after: u32,
) -> bool {
    let type_same = match (previous.type_id(before), next.type_id(after)) {
        (Ok(a), Ok(b)) => string_same(previous, a, next, b),
        _ => false,
    };

    if !type_same {
        return false;
    }

    if !same_events(previous, before, next, after) {
        return false;
    }

    let Ok(a) = previous.props(before) else {
        return false;
    };
    let Ok(b) = next.props(after) else {
        return false;
    };
    let a: Vec<(u32, u32)> = a.collect();
    let b: Vec<(u32, u32)> = b.collect();

    if a.len() == b.len()
        && a.iter().all(|(key, value)| {
            b.iter().any(|(other_key, other_value)| {
                string_same(previous, *key, next, *other_key)
                    && value_same(previous, *value, next, *other_value)
            })
        })
    {
        return true;
    }

    json_props_same(previous, &a, next, &b, 0)
}

fn string_same(
    previous: &TreeBuffer<'_>,
    previous_id: u32,
    next: &TreeBuffer<'_>,
    next_id: u32,
) -> bool {
    match (previous.string(previous_id), next.string(next_id)) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

fn value_same(
    previous: &TreeBuffer<'_>,
    previous_index: u32,
    next: &TreeBuffer<'_>,
    next_index: u32,
) -> bool {
    let (Ok(a), Ok(b)) = (previous.value(previous_index), next.value(next_index)) else {
        return false;
    };

    match (a, b) {
        (Value::Null, Value::Null) => true,
        (Value::Undefined, Value::Undefined) => true,
        (Value::Opaque, Value::Opaque) => true,
        (Value::Bool(a), Value::Bool(b)) => a == b,
        (Value::Number(a), Value::Number(b)) => {
            (a.is_nan() && b.is_nan()) || a.to_bits() == b.to_bits()
        }
        (Value::String(a), Value::String(b)) => string_same(previous, a, next, b),
        (
            Value::Array { start: a, len },
            Value::Array {
                start: b,
                len: other,
            },
        ) => {
            len == other
                && (0..len).all(|offset| value_same(previous, a + offset, next, b + offset))
        }
        (
            Value::Object { start: a, count },
            Value::Object {
                start: b,
                count: other,
            },
        ) => {
            count == other
                && (0..count).all(|offset| {
                    let (Ok((key, value)), Ok((other_key, other_value))) =
                        (previous.prop(a + offset), next.prop(b + offset))
                    else {
                        return false;
                    };

                    string_same(previous, key, next, other_key)
                        && value_same(previous, value, next, other_value)
                })
        }
        _ => false,
    }
}

fn json_dropped(value: Value) -> bool {
    matches!(value, Value::Undefined | Value::Opaque)
}

fn json_nullish(value: Value) -> bool {
    match value {
        Value::Undefined | Value::Null | Value::Opaque => true,
        Value::Number(number) => !number.is_finite(),
        _ => false,
    }
}

fn json_props_same(
    previous: &TreeBuffer<'_>,
    a: &[(u32, u32)],
    next: &TreeBuffer<'_>,
    b: &[(u32, u32)],
    depth: usize,
) -> bool {
    let mut a = a
        .iter()
        .filter(|(_, value)| !matches!(previous.value(*value), Ok(value) if json_dropped(value)));
    let mut b = b
        .iter()
        .filter(|(_, value)| !matches!(next.value(*value), Ok(value) if json_dropped(value)));

    loop {
        match (a.next(), b.next()) {
            (None, None) => return true,
            (Some((key, value)), Some((other_key, other_value))) => {
                if !string_same(previous, *key, next, *other_key)
                    || !json_value_same(previous, *value, next, *other_value, depth + 1)
                {
                    return false;
                }
            }
            _ => return false,
        }
    }
}

fn json_value_same(
    previous: &TreeBuffer<'_>,
    previous_index: u32,
    next: &TreeBuffer<'_>,
    next_index: u32,
    depth: usize,
) -> bool {
    if depth > MAX_DEPTH {
        return false;
    }

    let (Ok(a), Ok(b)) = (previous.value(previous_index), next.value(next_index)) else {
        return false;
    };

    if json_nullish(a) || json_nullish(b) {
        return json_nullish(a) && json_nullish(b);
    }

    match (a, b) {
        (Value::Bool(a), Value::Bool(b)) => a == b,
        (Value::Number(a), Value::Number(b)) => a == b,
        (Value::String(a), Value::String(b)) => string_same(previous, a, next, b),
        (
            Value::Array { start: a, len },
            Value::Array {
                start: b,
                len: other,
            },
        ) => {
            len == other
                && (0..len).all(|offset| {
                    json_value_same(previous, a + offset, next, b + offset, depth + 1)
                })
        }
        (
            Value::Object { start: a, count },
            Value::Object {
                start: b,
                count: other,
            },
        ) => {
            let a: Vec<(u32, u32)> = (0..count)
                .filter_map(|offset| previous.prop(a + offset).ok())
                .collect();
            let b: Vec<(u32, u32)> = (0..other)
                .filter_map(|offset| next.prop(b + offset).ok())
                .collect();

            json_props_same(previous, &a, next, &b, depth + 1)
        }
        _ => false,
    }
}

fn path_text(paths: &NodePaths, node: u32) -> String {
    String::from_utf8_lossy(paths.bytes(node)).into_owned()
}

fn number_json(number: f64) -> Json {
    if !number.is_finite() {
        return Json::Null;
    }

    if number == 0.0 {
        return Json::Number(0.into());
    }

    if number.fract() == 0.0 {
        if number >= 0.0 && number <= u64::MAX as f64 {
            return Json::Number((number as u64).into());
        }

        if number >= i64::MIN as f64 && number <= i64::MAX as f64 {
            return Json::Number((number as i64).into());
        }
    }

    serde_json::Number::from_f64(number).map_or(Json::Null, Json::Number)
}

fn string_json(buffer: &TreeBuffer<'_>, id: u32) -> Json {
    match buffer.string(id) {
        Ok(bytes) => Json::String(String::from_utf8_lossy(bytes).into_owned()),
        Err(_) => Json::String(String::new()),
    }
}

fn value_json(buffer: &TreeBuffer<'_>, index: u32) -> Json {
    match buffer.value(index) {
        Ok(Value::Null) | Ok(Value::Undefined) | Ok(Value::Opaque) => Json::Null,
        Ok(Value::Bool(flag)) => Json::Bool(flag),
        Ok(Value::Number(number)) => number_json(number),
        Ok(Value::String(id)) => string_json(buffer, id),
        Ok(Value::Array { start, len }) => Json::Array(
            (start..start + len)
                .map(|index| value_json(buffer, index))
                .collect(),
        ),
        Ok(Value::Object { start, count }) => {
            let mut map = Map::new();

            for index in start..start + count {
                let Ok((key, value)) = buffer.prop(index) else {
                    continue;
                };

                if matches!(buffer.value(value), Ok(value) if json_dropped(value)) {
                    continue;
                }

                let Ok(key) = buffer.string(key) else {
                    continue;
                };

                map.insert(
                    String::from_utf8_lossy(key).into_owned(),
                    value_json(buffer, value),
                );
            }

            Json::Object(map)
        }
        Err(_) => Json::Null,
    }
}

fn props_json(buffer: &TreeBuffer<'_>, node: u32) -> Json {
    let mut map = Map::new();

    if let Ok(props) = buffer.props(node) {
        for (key, value) in props {
            if matches!(buffer.value(value), Ok(value) if json_dropped(value)) {
                continue;
            }

            let Ok(key) = buffer.string(key) else {
                continue;
            };

            map.insert(
                String::from_utf8_lossy(key).into_owned(),
                value_json(buffer, value),
            );
        }
    }

    Json::Object(map)
}

fn node_json(buffer: &TreeBuffer<'_>, node: u32, paths: &NodePaths) -> Json {
    let mut map = Map::new();

    map.insert(
        "id".to_string(),
        Json::Number(buffer.id(node).unwrap_or(0).into()),
    );
    map.insert(
        "type".to_string(),
        string_json(buffer, buffer.type_id(node).unwrap_or(0)),
    );
    map.insert("props".to_string(), props_json(buffer, node));
    map.insert("path".to_string(), Json::String(path_text(paths, node)));

    let children = children(buffer, node);

    if !children.is_empty() {
        map.insert(
            "children".to_string(),
            Json::Array(
                children
                    .iter()
                    .map(|child| node_json(buffer, *child, paths))
                    .collect(),
            ),
        );
    }

    let events: Vec<u32> = buffer
        .events(node)
        .map(Iterator::collect)
        .unwrap_or_default();

    if !events.is_empty() {
        map.insert(
            "events".to_string(),
            Json::Array(
                events
                    .iter()
                    .map(|event| string_json(buffer, *event))
                    .collect(),
            ),
        );
    }

    Json::Object(map)
}

fn shallow_json(buffer: &TreeBuffer<'_>, node: u32, paths: &NodePaths) -> Json {
    shallow_of(&node_json(buffer, node, paths))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::diff_trees;
    use crate::tree_buffer::BufferWriter;

    fn patch_text(previous: &Json, next: &Json) -> String {
        match diff_trees(previous, next) {
            Some(patches) => serde_json::to_string(&patches).unwrap(),
            None => "<full>".to_string(),
        }
    }

    fn buffer_patch_text(previous: &Json, next: &Json) -> String {
        let before = BufferWriter::from_tree(previous, 1).expect("writes");
        let after = BufferWriter::from_tree(next, 2).expect("writes");
        let previous = TreeBuffer::parse(&before).expect("parses");
        let next = TreeBuffer::parse(&after).expect("parses");

        match diff_buffers(&previous, &next) {
            Some(patches) => serde_json::to_string(&patches).unwrap(),
            None => "<full>".to_string(),
        }
    }

    fn assert_parity(previous: &Json, next: &Json) {
        assert_eq!(
            buffer_patch_text(previous, next),
            patch_text(previous, next),
            "previous: {previous}\nnext: {next}"
        );
    }

    fn base() -> Json {
        json!([
            {
                "id": 1,
                "type": "column",
                "props": { "key": "root", "gap": 8 },
                "path": "/root",
                "children": [
                    {
                        "id": 2,
                        "type": "text",
                        "props": { "key": "a", "text": "hello" },
                        "path": "/root/a"
                    },
                    {
                        "id": 3,
                        "type": "text",
                        "props": { "key": "b", "text": "world" },
                        "path": "/root/b",
                        "events": ["click"]
                    }
                ]
            }
        ])
    }

    #[test]
    fn equal_trees_make_no_patches() {
        assert_parity(&base(), &base());
    }

    #[test]
    fn one_prop_changed() {
        let mut next = base();

        next[0]["props"]["gap"] = json!(9);

        assert_parity(&base(), &next);
    }

    #[test]
    fn one_prop_reordered() {
        let mut next = base();

        next[0]["children"][0]["props"] = json!({ "text": "hello", "key": "a" });

        assert_parity(&base(), &next);
    }

    #[test]
    fn events_changed() {
        let mut next = base();

        next[0]["children"][1]["events"] = json!(["input"]);

        assert_parity(&base(), &next);
    }

    #[test]
    fn type_changed_at_a_child() {
        let mut next = base();

        next[0]["children"][0]["type"] = json!("button");

        assert_parity(&base(), &next);
    }

    #[test]
    fn text_prop_changed_deep() {
        let mut next = base();

        next[0]["children"][1]["props"]["text"] = json!("there");

        assert_parity(&base(), &next);
    }

    #[test]
    fn added_child() {
        let mut next = base();

        next[0]["children"][0]["children"] = json!([
            {
                "id": 4,
                "type": "text",
                "props": { "key": "g", "text": "deep" },
                "path": "/root/a/g"
            }
        ]);

        assert_parity(&base(), &next);
    }

    #[test]
    fn removed_child() {
        let mut previous = base();

        previous[0]["children"][0]["children"] = json!([
            {
                "id": 4,
                "type": "text",
                "props": { "key": "g", "text": "deep" },
                "path": "/root/a/g"
            }
        ]);

        assert_parity(&previous, &base());
    }

    #[test]
    fn the_mirror_keeps_the_previous_buffer() {
        let previous = base();
        let mut next = base();

        next[0]["props"]["gap"] = json!(9);

        let before = BufferWriter::from_tree(&previous, 1).expect("writes");
        let after = BufferWriter::from_tree(&next, 2).expect("writes");

        remember("window", &before).expect("remembers");

        assert_eq!(
            diff_cached("window", &after).expect("diffs"),
            Some(patch_text(&previous, &next))
        );
        assert_eq!(
            diff_cached("window", &after).expect("diffs"),
            Some("[]".to_string())
        );
    }

    struct Lcg(u64);

    impl Lcg {
        fn next(&mut self) -> u64 {
            self.0 = (self.0.wrapping_mul(1103515245).wrapping_add(12345)) % 2147483648;

            self.0
        }

        fn pick(&mut self, len: usize) -> usize {
            (self.next() % len as u64) as usize
        }

        fn chance(&mut self, percent: u64) -> bool {
            self.next() % 100 < percent
        }
    }

    fn random_child(rng: &mut Lcg, index: usize) -> Json {
        let key = format!("k{index}");
        let path = format!("/root/{key}");
        let kind = ["text", "row", "input"][rng.pick(3)];
        let mut props = Map::new();

        props.insert("key".to_string(), json!(key));
        props.insert("text".to_string(), json!(format!("t{}", rng.pick(10))));
        props.insert("gap".to_string(), json!(rng.pick(5)));

        if rng.chance(30) {
            props.insert("flag".to_string(), json!(rng.chance(50)));
        }

        if rng.chance(25) {
            props.insert("extra".to_string(), json!([rng.pick(3), "x", null]));
        }

        if rng.chance(25) {
            props.insert(
                "nested".to_string(),
                json!({"a": rng.pick(4), "b": ["y", true]}),
            );
        }

        let mut node = Map::new();

        node.insert("id".to_string(), json!(index + 1));
        node.insert("type".to_string(), json!(kind));
        node.insert("props".to_string(), Json::Object(props));
        node.insert("path".to_string(), json!(path));

        if rng.chance(40) {
            node.insert(
                "children".to_string(),
                json!([{
                    "id": 1000 + index,
                    "type": "text",
                    "props": { "key": "g", "text": format!("d{}", rng.pick(3)) },
                    "path": format!("{path}/g"),
                }]),
            );
        }

        if rng.chance(30) {
            node.insert("events".to_string(), json!(["click"]));
        }

        Json::Object(node)
    }

    fn random_tree(rng: &mut Lcg) -> Json {
        let count = 2 + rng.pick(4);
        let children: Vec<Json> = (0..count).map(|index| random_child(rng, index)).collect();

        json!([{
            "id": 1,
            "type": "column",
            "props": { "key": "root", "gap": 8 },
            "path": "/root",
            "children": children,
        }])
    }

    fn mutate(rng: &mut Lcg, tree: &Json) -> Json {
        let mut next = tree.clone();
        let mut children: Vec<Json> = next[0]
            .get("children")
            .and_then(Json::as_array)
            .cloned()
            .unwrap_or_default();

        match rng.pick(6) {
            0 => {
                for index in (1..children.len()).rev() {
                    let other = rng.pick(index + 1);

                    children.swap(index, other);
                }
            }
            1 => {
                if !children.is_empty() {
                    children.remove(rng.pick(children.len()));
                }
            }
            2 => {
                let index = rng.pick(children.len() + 1);

                children.insert(index, random_child(rng, 100 + index));
            }
            3 => {
                if !children.is_empty() {
                    let index = rng.pick(children.len());

                    children[index]["props"]["text"] = json!(format!("u{}", rng.pick(10)));
                }
            }
            4 => {
                if !children.is_empty() {
                    let index = rng.pick(children.len());

                    children[index]["type"] = json!(if rng.chance(50) { "button" } else { "text" });
                }
            }
            _ => {
                if !children.is_empty() {
                    let index = rng.pick(children.len());
                    let copy = children[index].clone();

                    children.insert(index, copy);
                }
            }
        }

        if children.is_empty() {
            next[0]
                .as_object_mut()
                .expect("root is an object")
                .remove("children");
        } else {
            next[0]["children"] = Json::Array(children);
        }

        next
    }

    #[test]
    fn a_hundred_random_rounds_match_the_json_path() {
        let mut rng = Lcg(2024);
        let mut tree = random_tree(&mut rng);

        for _ in 0..100 {
            let next = mutate(&mut rng, &tree);

            assert_parity(&tree, &next);
            tree = next;
        }
    }
}
