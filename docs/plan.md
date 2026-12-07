# Plan

Thin slices that really work. Each step adds one real capability on top of the last one,
and nothing is built for a future that has not arrived yet.

## Layout

```
crates/
  nerv-cli/        the binary: nerv run file.ts
  nerv-runtime/    event loop, ops, the nerv:* modules
  nerv-engine/     a thin engine trait
  engine-quickjs/  the trait on rquickjs and QuickJS-ng
packages/
  pulsar-runtime/  the engine-side runtime of Pulsar apps, moved out of Pulsar
```

The engine trait starts thin: run a module, call a function, make a promise. What else
needs abstracting shows up once there is a second engine, not before.

## Steps

0. **Skeleton.** The workspace above; `nerv` builds and does nothing yet.
1. **Hello world.** `nerv run hello.js` runs an ES module; `console.log` is written in
   Rust; an error prints with its stack and line number, and the exit code is 1.
2. **TypeScript and modules.** oxc strips the types before running; relative imports
   resolve from the importing file. `nerv run hello.ts` works.
3. **Event loop.** JS lives on one thread; all IO goes to Tokio and comes back as a
   promise; `setTimeout` and `await fs.readFile()` never block JS. This is where "the UI
   thread does no IO" stops being a convention and becomes how the runtime is built.
4. **First modules.** `nerv:fs`, timers, `fetch`: enough to write real scripts.
5. **Something real.** A tool that hashes a folder with sha256, compared with the same
   script on Bun: what is missing and what is slow.
6. **A script cannot take the runtime down.** `exit` stops the script, not the process,
   and an uncaught error in one test fails that test, not its file.
7. **Time and cancelling.** `performance.now`, `AbortController` and `AbortSignal.timeout`
   for `fetch` and timers.
8. **Streams and buffers.** Bodies and files read in pieces; bytes cross between Rust and
   JS without being copied. Done for the way into JS (files, bodies, `ReadableStream`);
   bytes going out are still copied once, since the JS buffer can change while a Tokio
   thread writes it.
9. **Packages.** Bare imports from `node_modules` and `package.json`. Done, with
   CommonJS: `require`, export names read from the code, and a global `process`.
10. **Node's modules, the common part.** `path`, `util` (`format`, `inspect`,
    `promisify`, `TextEncoder`), `events`, `buffer`, `os`, and `fs` over `nerv:fs`: what
    `react-dom/server` and `typescript` stop at. Each one only as far as real packages
    need it. Done, with `crypto`, `url`, `URL` and the small globals; each checked
    against Node 26. TypeScript's compiler runs.
11. **Writing out.** `process.stdout.write` and `stderr` without a newline, and
    `WritableStream`, `TransformStream` and piping. Done.
12. **Serving.** An HTTP server on Tokio with `Request` and `Response`, the first piece
    of ARK's server. Done: `nerv:http` on hyper, about 47k requests a second (Node 42-45k, Bun 110k).
13. **SQLite.** `nerv:sqlite` on rusqlite, and `bun:sqlite` over it, for ARK's core.
    Done; a call costs about 3 us against Bun's 0.7.
14. **ARK's core on nerv.** Run ARK's storage code unchanged, and fix what it stops at.
    Its test suite passes but for one timing test: child processes, `Bun`'s global,
    `Intl.Collator`, Web Workers, byte paths and file modes were what it took.
15. **Speed where the interpreter is slow.** A bytecode cache for big packages (done:
    the TypeScript compiler imports in 0.23 s instead of 0.52), and a look at what ARK's
    hash search spends.
16. **The ARK server.** ARK's core behind `nerv:http`, on the machine with the disk.
17. **The runtime under Pulsar, in this repo.** The engine-side half of Pulsar
    (protocol, transports, platform adapters, capabilities) moved here as
    `packages/pulsar-runtime`; Pulsar keeps the host, the SDK and the CLI. The
    package's tests run under `nerv test`, which is what fills this runtime's
    gaps for Pulsar: `spyOn` in `nerv:test`, write-mode `fs.promises.open` with
    `FileHandle.sync` were its first two.

## Speed, measured

The cheap global levers first, and two already tried. **mimalloc as the
global allocator** helped the allocation-heavy ops but slowed the startup by
about 14% — the one number nerv lives on — so it stayed out. **mimalloc as
the engine's own heap**, through rquickjs's allocator hook (no header, no
rounding per allocation, unlike the `rust-alloc` bridge), was tried against
the system allocator in interleaved runs and lost the same way: the startup
+11%, the op bridge and pure JSON parity. QuickJS allocates millions of
tiny values that reference counting frees at once, and glibc's tcache is
excellent at that shape. LTO and one codegen unit were already in.

PrimJS was studied where it stands, not taken: its interpreter generates
per-architecture assembly through a patched LLVM, and the pregenerated
handlers are arm64 only — on Linux x86_64 the build falls back to QuickJS's
own interpreter and loses to quickjs-ng (about 1971 ms against 1623 ms on a
mixed CPU load; the +56% over upstream QuickJS and the parity with V8
jitless are arm64 numbers). It builds with clang, not gcc: the engine
headers use compound literals gcc rejects. The path back to it: when
pulsar's Android target runs on nerv, PrimJS behind the engine trait buys
the arm64 gains for that platform; or their x86_64 handlers arrive.

`bench/core.ts` carries the core numbers now: a converted op call (8.4–9.5 ms
per 1000-node tree across the bridge), pure JSON work (about 4.2 ms), and a
string-heavy loop (about 0.6 ms); `bench/startup.sh` keeps the startup
against bun, node and qjs. The levers that remain: bytecode for the builtin
modules at boot, zero-copy `Uint8Array` hand-offs for byte-heavy ops,
`Records` for sqlite's row conversions, prepared statements, bytecode for a
whole app bundle at build time, and PrimJS's techniques — its interpreter
and tracing GC — studied from its sources rather than re-built.

## How the split works

Pulsar apps run on this runtime, and the rule for what lives where: **JS
orchestrates, Rust computes**. nerv is the puppeteer — the event loop, glue and
promises; everything CPU-bound moves into Rust ops or the host. Measured on the
UI work: a 1000-row rerender costs about 44 ms of JS under nerv (build+serialize
22, diff 15) against 3.7 ms under Bun's JIT, so the tree diff and the
serialization walk are the first candidates for a `ui.diff` op; a 100-row
rerender at 4 ms is already within one frame. Startup went the other way: nerv
boots in 2.4 ms against Bun's 9.6, and a Pulsar app reaches the first frame as
fast as it did on Bun, because the host and QML dominate.

From the first day:

- **Tests**: a folder of JS files run by `nerv test`; parts of test262 later.
- **Startup benchmark**: `nerv run hello.ts` against bun, node and qjs. Fast startup is
  the strong card, so it is measured from the start.

## Later

ARK's core on nerv, as a server on the machine with the disk, with the phone and other
computers as remotes: SQLite, file hashing, spawning programs, an HTTP server, shims for
`fs`, `path` and `bun:sqlite`. It waits until the foundation above is in place.
