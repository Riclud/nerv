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

## Immediate items: closed

Both landed in `39290d0`; re-verified after the fact (engine-compare rerun,
full suite green).

### A. Batched APIs by default (the measured lever)

`fs.readMany`/`writeMany`/`removeMany`/`copyMany`, `sqlite.runMany` (one
preparation, its own transaction, the whole batch rolled back on error) with
`Statement.runMany(rows)` and `db.runMany(sql, rows)`, and the nerv platform's
recursive copy does one `copyMany` instead of an op per file. The README shows
the batched forms first. `examples/engine-compare` keeps the numbers: 1000
small files write 42→10 ms, read 36→8 ms, remove 33→6 ms; 20000 inserts
75→18 ms.

### B. WTF-8 exactness at the boundary

`json.rs` is the one helper both walks share: `wtf8` hands over the engine's
bytes, `push_json_bytes` escapes a lone surrogate as `\uXXXX` as JSON does.
`ui.rs node_json`/`path_of` and `render.rs` key/type/slots/itemKeys go through
it, so a `\ud800` key or path stays distinct instead of falling back to its
index. Tests: the helper's unit tests, `tests/js/ui-diff.js`, `render.test.ts`.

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

1. A and B are closed; E is next: the biggest gain that needs no engine change.
2. C, D, F last: each is an architecture change with its own risk.

## AOT bytecode: where it stands

Done in nerv:

- `PULSAR_BYTECODE_DIR` is read before the user cache; file names are
  `nerv-<version>-<format>-<sha256>.qbc` (`crates/nerv-runtime/src/modules.rs`).
- Names are keyed relative to `PULSAR_ROOT` (`stable_name`), so the shipped
  file matches on every machine; the root is canonicalized like module names.
  The buildId is no longer part of the key, so it can be hashed after the
  bytecode exists.
- `run_main` reads bytecode for the main module too, not only imports
  (`crates/engine-quickjs/src/lib.rs`), and writes what it compiles back.
- `nerv run <file> --compile-only [--out <dir>]` writes the module's bytecode
  under that name; measured on a 4000-line module: 180 ms without the shipped
  bytecode, 79 ms with it.

Done in pulsar (`1465e86`): `packNerv` writes the bundle to the assembly dir,
runs `nerv run runtime.mjs --compile-only` with `PULSAR_ROOT =
realpath(assembly)` and `--out assembly/bytecode`, packs `bytecode/` beside
`runtime.mjs`, and the launcher sets `PULSAR_BYTECODE_DIR=<root>/bytecode`.
Dev skips it (the runtime sources load from the checkout).

Lesson from the suite: the key holds nerv's version, not a build id, so two
different engine builds of 0.1.0 share cache entries; clear the cache when
the engine changes. The text-import failure that first suggested this was
not staleness, though: quickjs dropped import attributes when a module was
read back from bytecode, so EVERY warm cache broke `with { type: "text" }`.
Fixed in `e18f22c`: modules serialize their attributes, BC_VERSION is 30 and
nerv's BYTECODE_FORMAT is 2.

## Bytecode passes: closed

The three PrimJS passes are in `third_party/rquickjs-sys/quickjs/quickjs.c`
(constant folding, TDZ check downgrade with dead `set_loc_uninitialized`
removal, frequency reordering), and the JS suite passes 89/89 on a rebuilt
engine. A clean A/B (two release builds, two runs each on `compute.js` and
`bench/core.ts`) found no reproducible speed win: the best runs were better
(arith 168 vs 192 ms, objects 69 vs 85 ms) but the second runs overlapped and
the bridge numbers did not move. The passes stay for smaller bytecode and
fewer checks; no speed is claimed. A real verdict needs a startup.sh-style
stand with many interleaved runs.

Next engine experiment if wanted: inline caching for property access, the
one place the gap to bun is largest (16x on the fields loop).

## Parity sweep (both ui walks against the SDK)

The one mismatch that hits ordinary data in both walks: the JSON fallback
compares props as a map, while the SDK's `JSON.stringify` is order-sensitive
(`{x:1,y:2}` vs `{y:2,x:1}`: SDK patches, nerv does not). Next: `toJSON` and
boxed primitives in the raw walk's node text, `Uint8Array` vs an index-keyed
object in the value walk, and `diff` leaving a stale cache after a null.
The rest (array holes in events, non-string paths) is reachable only with
hand-built trees.
