# nerv

A JavaScript and TypeScript runtime in Rust: QuickJS-ng through rquickjs, TypeScript
stripped by oxc. It grows toward the center of the stack: the runtime under Pulsar apps,
the server side, sync and storage.

The runtime under Pulsar apps already lives here:
[packages/pulsar-runtime](packages/pulsar-runtime) holds the engine-side half
of Pulsar — the host protocol and framing, the stdio and embedded QuickJS
transports, the platform adapters and the capability implementations, with
their tests. It imports the app-facing SDK as `pulsar`, which Pulsar's
checkout provides through a `node_modules` link (`PULSAR_NERV_ROOT` names the
checkout from Pulsar's side, default a sibling directory). Tests run under
both engines: `bun test packages/pulsar-runtime`, or `nerv test packages/pulsar-runtime`.

How it grows: [docs/plan.md](docs/plan.md).

## Using it

Install from GitHub Releases:

```sh
curl -fsSL https://get.nervjs.org | sh
```

On Windows:

```powershell
powershell -c "irm https://get.nervjs.org/install.ps1 | iex"
```

Or build from source:

```
cargo build --release
target/release/nerv run script.ts [args...]
```

A script is an ES module, JavaScript or TypeScript. Relative imports work, top-level `await`
works, and timers and `console` are there. `nerv script.ts` without `run` does the same,
for tools that start a runtime the way they start Bun or Node.

### Packages

`import x from "pkg"` finds `node_modules/pkg` next to the importing file or above it, and
the file through its `package.json` as Node does: `exports` with subpaths, `*` patterns and
the conditions `nerv`, `import` and `default` (not `node`, whose code wants Node's own
modules), else `module`, `main` or `index.js`. As in Bun, a path without an extension is
tried with `.ts`, `.tsx`, `.js`, `.mjs` and `.mts`, and a directory by its `index` file.
A `.json` file imports as its parsed value.

CommonJS packages work: a file in `node_modules` without `import` or `export` (and not in
a `"type": "module"` package), or any `.cjs` file, runs through `require`. Importing one
gives `module.exports` as the default and the names found in its code (`exports.x =`,
`module.exports = { x }`, `Object.defineProperty(exports, "x", ...)`, re-exported requires)
as named exports. `require` of an ES module fails with `ERR_REQUIRE_ESM`.

`require` of an ES module without top-level await gives its namespace, as in Node 22.

### Node's modules

nerv has copies of the parts of Node's modules that packages use, as `node:path` and plain
`path` alike (a module of Node wins over a package of the same name, as in Node). Each one
is checked against Node 26: the test prints the same thing on both.

- `path`: POSIX, with Node's algorithms; `path.win32` is the same object for now.
- `util`: `format` and `inspect` (nerv's console), `promisify`, `callbackify`,
  `inherits`, `deprecate`, `types`, `isDeepStrictEqual`, `TextEncoder`/`TextDecoder`.
- `events`: `EventEmitter` with Node's order and error rules, and `once`.
- `os`: `EOL`, `platform`, `arch`, `type`, `homedir`, `tmpdir`, `hostname`,
  `networkInterfaces`, `availableParallelism`, `totalmem`, `freemem` (MemAvailable, as libuv),
  `uptime`, `loadavg`, `release`, `version`, `machine`, `userInfo`.
- `buffer`: `Buffer` (also a global) with utf8, hex, base64, base64url, latin1, ascii and
  utf16le, slices over the same memory, numbers read and written.
- `fs` and `fs/promises`: the `*Sync` functions, the promises and the callbacks, with
  `Stats` and `Dirent`. The `*Sync` ones block as in Node; `nerv:fs` never does.
  `watch` (and `fs/promises` `watch`) runs on inotify, Linux only, with `recursive`; an open
  watcher keeps the program alive until `close()`. `unref()` pauses delivery until `ref()`.
  `cpSync` (and `cp`: `recursive`, `force`, `errorOnExist`, `filter`, `dereference`,
  `verbatimSymlinks`), `symlink`, `readlink` and `globSync` (`*`, `?`, `**`, a `cwd`).
  Reading by position: `openSync`/`readSync`/`closeSync` (read-only, `position` or the
  current one), `fs.promises.open()` giving a `FileHandle` with `read` (`{buffer, offset,
  length, position}` or positional arguments), `readFile`, `stat`, `close`, and
  `createReadStream(path, { start, end, highWaterMark, encoding })` (`end` inclusive, as in
  Node): `data`, `end`, `close`, `error`, `pipe`, `destroy`, async iteration; no `readable`
  event. Only `createReadStream` is a stream so far.
- `readline`: `createInterface({ input })` gives `line` events, `close` and the lines as an
  async iterator; no prompt or terminal editing.
- `crypto`: `createHash` and `createHmac` (sha1, sha256, sha384, sha512; no md5),
  `hash`, `randomBytes`, `randomInt`, `randomUUID`, `timingSafeEqual`.
- `url`: `URL`, `URLSearchParams`, `fileURLToPath`, `pathToFileURL`.
- `assert` (and `assert/strict`): the checks, with Node's messages and `ERR_ASSERTION`.
- `module`: `createRequire`, `builtinModules`, `isBuiltin`.
- `tty.isatty`, `process` (the global itself), `v8.startupSnapshot`.

The others (`http`, `stream`, `child_process`, ...) are not here yet: an import of one
fails, and `require` of one fails with `MODULE_NOT_FOUND`, which code that only tries them
expects.

A global `process` is there for packages that read it: `env`, `argv`, `platform`, `arch`,
`pid`, `cwd()`, `exit()`, `nextTick()`, `hrtime()`, and `stdout`/`stderr` with `write` and
`isTTY`; scripts should import `nerv:process`. `process.on` hears `SIGHUP`, `SIGINT`,
`SIGQUIT`, `SIGTERM` and the like, and a listener does not keep the program alive. Once a
signal has been listened for, the default action (ending the program) is not restored.

What was tried: `css-select`, `node-html-parser`, `source-map`, `drizzle-orm`, `react`,
`fflate`, `semver`, `three`, `uuid`, `mime-types`, `ms`, `debug`, `sanitize-filename` and
the TypeScript compiler work. `prettier` and `react-dom/server` stop at `stream`.

A CommonJS file of 64 KiB or more is compiled once and its bytecode kept in
`$XDG_CACHE_HOME/nerv/bytecode` (`~/.cache` by default), named by the hash of the file's
name, its code and nerv's version; `NERV_NO_CACHE=1` turns it off. The TypeScript compiler
(9 MB) imports in 0.52 s the first time and 0.23 s after, and `transpileModule` end to end
takes 0.25 s against Node's 0.31. The bytecode keeps the source, so `toString` of a
function reads the same on every run; that makes it big (38 MB for that compiler).

### Code written for Bun

`bun:sqlite` and `bun:test` are nerv's `nerv:sqlite` and `nerv:test`, and a global `Bun`
has what such code reaches for: `Bun.file` (`text`, `json`, `bytes`, `stream`, `exists`,
`size`, `delete`, `slice(start, end, type)`: a byte range read only when asked, so
`new Response(Bun.file(p).slice(a, b))` streams just that range), `Bun.write` (text, bytes, a `Blob`, a `Response` or another file, which
is copied), `Bun.CryptoHasher`, `Bun.spawn` and `Bun.spawnSync`, `Bun.argv`, `Bun.env` and
`Bun.sleep`, `Bun.which`; `Bun.spawn` takes `stdio: [in, out, err]`. `import { spawnSync } from "bun"` gives the same members. A
`with { type: "text" }` import gives the file as a string. `import.meta.dir`, `path` and `file` are there as well as Node's `dirname`
and `filename`. `nerv test` runs in UTC unless `TZ` is set, as `bun test` does.

ARK's own test suite, written for Bun, runs on nerv unchanged: 84 of its 85 tests pass.
The one left asks a search of 40 000 hashes to take under 15 s; Bun's JIT does it in
2.4 s, QuickJS in 16.5.

### Web globals

Besides `fetch`, `AbortController`, `ReadableStream` and the rest above: `URL` and
`URLSearchParams` (parsed by the `url` crate, which follows the WHATWG standard),
`crypto.getRandomValues` and `crypto.randomUUID`, `structuredClone`, `CustomEvent`,
`navigator`, `global`, `setImmediate`, `Blob`, `File`, `Request`, `Worker`,
`MessageEvent`, `ErrorEvent`, and `Intl.Collator`, by ICU4X's collator, which also makes
`localeCompare` follow the locale (the system's by default, from `LC_ALL`, `LC_COLLATE` or
`LANG`, as in Node). Not there: the rest of `Intl` and `WebAssembly` (QuickJS has
neither). `FormData` is there, and a body of one goes out as multipart; `formData()` reads
multipart and URL-encoded bodies, and `Response` and `Request` have `clone()`. Streams: readable, writable and transform, with `pipeTo`, `pipeThrough`, `tee` and the text encoding streams; byte streams with BYOB readers are not here.

`nerv:internal/*` modules are nerv's own and cannot be imported.

### `nerv:fs`

Every function returns a promise; IO never blocks JS. Failures are `Error`s with a Node
style `code` (`ENOENT`, `EACCES`, `EEXIST`, `EISDIR`, `ENOTDIR`, `ENOTEMPTY`, `EXDEV`,
`EINVAL`, `EIO`).

```ts
import { mkdir, readDir, readText, stat, writeText } from "nerv:fs"

await mkdir("out/logs", { recursive: true })
await writeText("out/logs/a.txt", "hello")

console.log(await readText("out/logs/a.txt"))
console.log((await stat("out/logs/a.txt")).size)
console.log(await readDir("out/logs")) // [{ name, isFile, isDirectory, isSymlink }]
```

`readText`, `readBytes`, `writeText`, `writeBytes`, `appendText`, `stat`, `lstat`,
`readDir`, `mkdir`, `remove`, `rename`, `copyFile`, `exists`, `setTimes`, `realPath`.

For many paths, the batched form is the fast one: one op crosses to Rust whatever the
count, instead of one per path.

```ts
import { copyMany, readMany, removeMany, writeMany } from "nerv:fs"

await writeMany([
  ["out/a.txt", "hello"],
  ["out/b.txt", new TextEncoder().encode("bytes too")],
])

const [a, b] = await readMany(["out/a.txt", "out/b.txt"]) // bytes, in the order asked

await copyMany([
  ["out/a.txt", "out/a2.txt"],
  ["out/b.txt", "out/b2.txt"],
])
await removeMany(["out/a.txt", "out/b.txt"], { recursive: false })
```

`readMany(paths)` answers each file's bytes; `writeMany([[path, textOrBytes], ...])`,
`removeMany(paths, { recursive })` and `copyMany([[from, to], ...])` do the rest. A
failure stops the batch at that path, as a series of calls would.

A file can also be opened and read or written a piece at a time:

```ts
import { create, open, readStream } from "nerv:fs"

await using out = await create("out/log.txt") // closed when the block ends
await out.write("one line\n")

const file = await open("big.bin") // options: write, append, create, truncate, createNew
const head = await file.read(16) // up to 16 bytes, or null at the end
const mid = await file.read(16, 1000) // from byte 1000; the next read goes on after it
await file.close()

for await (const piece of readStream("big.bin")) console.log(piece.length) // 64 KiB each
readStream("big.bin", { start: 100, end: 200 }) // only bytes 100 to 199 (end is exclusive)
```

A handle has `read(size, position?)`, `readAll()`, `write(textOrBytes)`, `close()` and `readable`, a
stream of the rest of the file that closes it at the end. `readAt(path, position, size)` and
`readRange(path, start, end)` give the bytes of one range without opening a handle. A handle that is collected without
being closed is closed then.

Bytes cross from Rust into JS without a copy: the `Uint8Array` is made over the buffer the
runtime read into. Reading a 300 MB file whole peaks at about 300 MB, and streaming it at
about 7 MB.

### `ReadableStream`

A global, as in the standard, for plain chunks: a source with `start`, `pull` and `cancel`,
a queue with a high water mark, `getReader()`, `cancel()`, `locked`, `for await` and
`ReadableStream.from(iterable)`, `tee`, `pipeTo` and `pipeThrough`. `WritableStream`
and `TransformStream` are there too, with `TextEncoderStream` and `TextDecoderStream`
(`TextDecoder` decodes in pieces with `{ stream: true }`). Byte streams with BYOB readers
are not.

### `console`

`log`, `info` and `debug` print to stdout, `warn` and `error` to stderr, formatted as Node
does: `{ a: 1, b: 'x' }`, `[ 1, 2, 3 ]`, `Map(1) { 'a' => 1 }`, `[Function: name]`, class
names, `<ref *1>` for cycles, `[Object]` below depth 2, long lines broken at about 80
characters, and the `%s %d %i %f %j %o %O %c %%` specifiers. Strings are quoted only inside
other values. A class can shape its own output with a method under
`Symbol.for("nodejs.util.inspect.custom")`, as in Node, and an error whose name is not its
class shows both, like `DOMException [AbortError]: m`. `tests/js/console.expected` is what
Node 26 prints for `tests/js/console.js`.

### `performance`

A global. `performance.now()` is a monotonic clock in milliseconds with the fraction of a
millisecond, counted from the start of the runtime; `performance.timeOrigin` is that start
on the wall clock, in milliseconds since 1970. Marks, measures and observers are not there.

### `AbortController`, `AbortSignal`

Globals, with `Event`, `EventTarget` and `DOMException`; they are compiled on the first use of
any of them. They follow Node: the default reason of an abort is a `DOMException` named
`AbortError`, `AbortSignal.timeout(ms)` aborts with one named `TimeoutError`, and
`AbortSignal.abort(reason)`, `AbortSignal.any(signals)`, `signal.throwIfAborted()`,
`signal.onabort` and `addEventListener("abort", ..., { once, signal })` are there.

```ts
const controller = new AbortController()

controller.signal.addEventListener("abort", () => console.log(controller.signal.reason.name))
controller.abort() // AbortError
```

Like Node's, the timer of `AbortSignal.timeout` does not keep the program alive: a script
that only waits on a timeout signal ends at once. A listener that throws does not stop the
other listeners; its error is thrown from a timer, so it ends the program like any other
uncaught error. `EventTarget` has no capture phase or bubbling, and `Event` has none of the
subclasses (`CustomEvent` and the rest).

### `nerv:process`

```ts
import { args, cwd, env, execPath, exit, scriptPath } from "nerv:process"
```

`args` are the arguments after the script (`nerv run x.ts a b` gives `["a", "b"]`),
`execPath` is the nerv binary and `scriptPath` the main file, both absolute. `env` is a
snapshot of the environment taken on import. `exit(code = 0)` stops the script at once:
no `catch` or `finally` sees it, and pending timers, ops and microtasks are dropped. The
runtime itself ends normally, so a host that runs scripts keeps running. Under `nerv test`,
`exit` throws an `Error` instead and fails the test that called it.

`stdout.write(text)` and `stderr.write(text)` print without adding a newline, and `stdin`
reads standard input: `for await (const piece of stdin)`, or `await stdin.text()`.

Programs are started with `spawn` and run to their end with `spawnSync`:

```ts
import { spawn, spawnSync } from "nerv:process"

const child = await spawn("ffmpeg", ["-i", "in.mp4", "-f", "null", "-"], { stderr: "pipe" })
const log = await new Response(child.stderr).text()
const code = await child.exited // 128 + the signal when one ended it

const { code: status, stdout } = spawnSync("git", ["rev-parse", "HEAD"], { input: "" })
```

stdin is ignored, stdout piped and stderr inherited unless `stdin`, `stdout` and `stderr`
say `"pipe"`, `"inherit"` or `"ignore"`; `cwd` and `env` (the whole environment) can be
given. A child has `pid`, `stdin` (`write`, `end`), `stdout` and `stderr` as streams,
`exited`, `exitCode`, `signalCode` and `kill(signal)`. `spawnSync` blocks the thread, as
Node's and Bun's do, and gives `{ code, signal, stdout, stderr }` with the output as bytes.

### Workers

```ts
const worker = new Worker(new URL("./search.ts", import.meta.url))

worker.onmessage = (event) => console.log(event.data)
worker.postMessage({ query: "cats" })
// in search.ts: self.onmessage = (event) => postMessage(work(event.data))
```

A worker runs on a thread of its own with its own engine, so a long computation there
leaves the main thread free. Messages are copied, not shared: plain objects, arrays, text,
numbers, booleans, null and `Uint8Array`s. An error in the worker, or one loading it,
comes to `onerror`. A worker keeps the program alive until it ends (`close()` in it),
`terminate()` stops it where it is (even in a loop that never yields), or `unref()` lets
the program end without it.

### `nerv:hash`

```ts
import { sha256, sha256File } from "nerv:hash"

sha256("abc") // a string is hashed as UTF-8; a Uint8Array works too
await sha256File("big.iso") // read and hashed in Rust, 1 MiB at a time
```

Both give the lowercase hex digest. `sha256File` fails with the same `code`s as `nerv:fs`,
and takes a `signal`: aborting rejects with its reason and stops the hashing thread at the
next megabyte.

### `nerv test`

`nerv test [path...]` finds `*.test.js` and `*.test.ts` files (skipping `node_modules`,
`target` and `.git`) and runs each in its own engine and event loop. Without a path it
looks in the current directory. The exit code is 1 when a test fails or no file is found.

```ts
import { expect, test } from "nerv:test"

test("adds", () => {
  expect(1 + 1).toBe(2)
})

test("reads later", async () => {
  await expect(Promise.resolve([1])).resolves.toEqual([1])
})
```

`test.skip` and `test.only` (only in its file) are there; tests run one after another in
declaration order. Matchers: `toBe`, `toEqual`, `toBeTruthy`, `toBeFalsy`, `toBeNull`,
`toBeUndefined`, `toContain`, `toThrow`, `toBeGreaterThan`, `toBeLessThan`, all with `.not`,
and `.resolves` / `.rejects` for promises. `toEqual` compares own enumerable string keys,
so an `undefined` property is not the same as a missing one. An error thrown in a timer
or a rejection nobody handled fails the test that is running when it surfaces, and the
tests after it still run. A test that is still pending when nothing is left to wait for
fails, and ends its file.

### `nerv:http`

```ts
import { serve } from "nerv:http"

const server = await serve({
  port: 3000, // 0 for any free port; hostname is 127.0.0.1 unless given
  async fetch(request) {
    const url = new URL(request.url)

    if (url.pathname === "/echo") return Response.json(await request.json())

    return new Response(`hello ${url.pathname}`)
  },
})

console.log(`listening on ${server.url}`) // the port is known at once
await server.finished // or server.stop()
```

The handler gets a standard `Request` and gives a `Response` (or a promise of one); a
`ReadableStream` body is sent a piece at a time, and a request body is read in pieces as
it comes. Requests are handled at the same time. A handler that throws gets a 500, or
what `onError(error)` gives. `stop()` takes no new connections and lets the ones in
flight finish; a `signal` stops the server too. A request's `signal` aborts when its client
goes away, so a long handler can stop. `server.requestIP(request)` says where a
request came from, and a body over `maxRequestBodySize` (128 MiB unless told) gets a 413.
HTTP/1.1 only, served by hyper.

With 64 keep-alive clients on the same 4-core machine it answers about 47k requests a
second, against 42k to 45k for Node and 110k for Bun.

### `nerv:sqlite`

The shape of `bun:sqlite` (the same module answers by that name too):

```ts
import { Database } from "nerv:sqlite"

const db = new Database("app.db") // or ":memory:"; { readonly, create }
db.run("CREATE TABLE IF NOT EXISTS notes (id INTEGER PRIMARY KEY, text TEXT)")

const add = db.query("INSERT INTO notes (text) VALUES ($text)")

// Many rows in one op: the statement is prepared once and run for all of them,
// in one transaction unless one is already open.
add.runMany([{ $text: "one" }, { $text: "two" }])

console.log(db.query("SELECT * FROM notes WHERE id > ?").all(0)) // [{ id: 1, text: 'one' }, ...]
```

`query` keeps one statement per SQL; `prepare` makes a new one. Statements have `all`,
`get` (or `null`), `values`, `run` (`{ changes, lastInsertRowid }`), `runMany(rows)` and
`iterate`; `db.runMany(sql, rows)` prepares and runs in one call. Blobs
are `Uint8Array`s, booleans are stored as 0 and 1. A transaction commits when its
function returns and rolls back when it throws, with savepoints when nested; `runMany`
makes its own transaction when the caller has none, and rolls the whole batch back on
the first failing row. Errors are `SQLiteError`s with SQLite's code
(`SQLITE_CONSTRAINT`, ...).

Queries answer at once on the JS thread, as in Bun: a trip to another thread costs more
than a query. Against `bun:sqlite`: 100k inserts in 201 ms (Bun 65), 100k gets in 318 ms
(74), a million rows read in 747 ms (341).

### `fetch`

A global, with `Headers` and `Response`.

```ts
const response = await fetch("https://example.com/api", {
  method: "POST",
  headers: { "content-type": "application/json" },
  body: JSON.stringify({ hello: "nerv" }),
})

console.log(response.status, await response.json())
```

Redirects are followed, and `fetch` resolves once the headers are in. The body waits in the
runtime: `response.body` is a `ReadableStream` of the pieces as they arrive, and `text()`,
`json()`, `bytes()` and `arrayBuffer()` read it whole in one go. A response nobody reads is
let go when it is collected. A body may be text, bytes, a `Blob`, `FormData`,
`URLSearchParams` or a `ReadableStream`, which goes out a piece at a time as it is written;
`fetch(request)` passes a request's body on as a stream, so a server can proxy one
unread. A network failure rejects with `TypeError("fetch failed")` whose `cause` has
the `code` (`ECONNREFUSED`, `ENOTFOUND`, ...).

Pass `signal` to cancel a request or give it a time limit:

```ts
const response = await fetch(url, { signal: AbortSignal.timeout(5000) })
```

Aborting rejects at once with `signal.reason` (a `DOMException` named `AbortError` or
`TimeoutError` unless you gave another) and stops the request in the runtime, closing its
connection; a signal that is already aborted rejects without a request. After `fetch` has
resolved, aborting stops the reading of the body: a read that waits rejects with the reason.
