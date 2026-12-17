# Optimization plans: nerv + pulsar

Written from the measurements of the December 2026 session. The immediate
items run first, with parallel explore agents; the deeper ones are separate
projects, each its own session.

## What was measured

- A 1000/2000-row rerender under release nerv: the engine's render path takes
  26/37 ms, the SDK's serialize+diff 33/43 ms, and the same SDK path under
  bun's JIT 6-7 ms. The interpreter, not the algorithms, is the gap.
- Converting two 1000-node trees across the op bridge costs ~10 ms even when
  the diff finds nothing; pure JSON parse+walk of 2000 nodes is ~5 ms.
- Batched work collapses the gap: 20000 sqlite inserts per row are ~2.5x
  behind bun, one bulk insert was ahead of it; 1000 small file writes are
  1.6x behind, one big file is at parity (`examples/engine-compare`).
- After the render fixes: unit, embedded, embedded-qml, error-overlay,
  image-cache, smoke and layout are green; desktop regressions pass singly.

## Immediate, next session (with agents)

### A. Batched APIs by default (the measured lever)

Already: `storage.setMany`, `sqlite transaction()`, one UI tree per frame,
`fs.readStream`.

To add or use: `fs.readMany`/`writeMany` (one op for many paths), a sqlite
bulk-insert helper, batched `remove`/`copy`, and the docs pointing at the
batched form first. Measure every addition with `examples/engine-compare`.

### B. WTF-8 exactness at the boundary

`render.rs push_json_bytes` already escapes lone surrogates as `\uXXXX`,
keeping keys distinct. What is left: rquickjs `String::to_string()` returns
Err on lone surrogates, so `ui.rs node_json`/`path_of`, and `render.rs`
key/type/slots/itemKeys lose them (a key falls back to its index). Fix
direction: read WTF-8 bytes instead of a Rust String, escape as JSON does,
and keep one helper shared by both walks. Verify with a test whose props and
keys hold `\ud800`.

## Deeper projects (one session each)

### C. Handles instead of values at the FFI

Goal: JS sees Rust objects as opaque handles (napi-like externals), Rust
keeps JS values as rooted handles; no intermediate value graph per call.

Why it is hard: rquickjs owns JSValues by lifetime, and the op boundary
currently converts everything into `nerv_engine::Value`. Stages: a rooted
handle type with explicit drop, an op ABI that passes handles, migrate the
hot ops (ui.diff, fs, sqlite), measure with `bench/core.ts`. Risk: high
(dangling handles on context reset).

### D. Shared memory for bytes

Goal: ArrayBuffers allocated by Rust's allocator, so fs/media/net hand over
memory instead of copying it.

Starting point: rquickjs's `allocator` feature is already on. Stages: an
allocator wrapper that can hand out memory JS owns, external ArrayBuffers
over Rust buffers, zero-copy in `fs.readBytes`/`writeBytes` and the net ops,
measure with `bench/core.ts`. Risk: medium-high (double free, lifetime).

### E. Compile the UI tree at build time

Goal: components/JSX compile to a template of static parts plus slots, so a
rerender builds almost nothing. The `build` phase is 24-30 ms of an 85 ms
1000-row rerender, and the component chain alone was measured at 12-15 ms
against 2.7 ms for plain objects.

Stages: a static template per component, slot tables, a codegen from the
component functions, then measure with `rerender-profile.ts`. Risk: medium
(changes the SDK's model).

### F. Flat binary tree buffer

Goal: the runtime writes a columnar buffer (ids, types, props offsets) that
Rust reads directly; JS writes only the changed slots.

This changes the SDK-host protocol, so it comes after E. Stages: buffer
format beside the JSON one, host apply path, switch the runtime, measure
with `bench/core.ts` and the regression suite. Risk: medium-high.

## Order

1. A and B now: small, measured, no protocol change.
2. E after them: the biggest gain that needs no engine change.
3. C, D, F last: each is an architecture change with its own risk.
