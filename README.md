# nerv

A JavaScript and TypeScript runtime in Rust: QuickJS-ng through rquickjs, TypeScript
stripped by oxc. It grows toward the center of the stack: the runtime under Pulsar apps,
the server side, sync and storage.

How it grows: [docs/plan.md](docs/plan.md).

## Using it

```
cargo build --release
target/release/nerv run script.ts [args...]
```

A script is an ES module, JavaScript or TypeScript. Relative imports work, top-level `await`
works, and timers and `console` are there.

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

### `nerv:hash`

```ts
import { sha256, sha256File } from "nerv:hash"

sha256("abc") // a string is hashed as UTF-8; a Uint8Array works too
await sha256File("big.iso") // read and hashed in Rust, 1 MiB at a time
```

Both give the lowercase hex digest. `sha256File` fails with the same `code`s as `nerv:fs`.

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

Redirects are followed and the body is read whole before `fetch` resolves; there are no
streams yet. A network failure rejects with `TypeError("fetch failed")` whose `cause` has
the `code` (`ECONNREFUSED`, `ENOTFOUND`, ...).

Pass `signal` to cancel a request or give it a time limit:

```ts
const response = await fetch(url, { signal: AbortSignal.timeout(5000) })
```

Aborting rejects at once with `signal.reason` (a `DOMException` named `AbortError` or
`TimeoutError` unless you gave another) and stops the request in the runtime, closing its
connection; a signal that is already aborted rejects without a request. Once `fetch` has
resolved the body is already in memory, so aborting later changes nothing (there are no
streams to cut yet).
