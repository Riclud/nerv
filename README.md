# nerv

A JavaScript and TypeScript runtime in Rust: QuickJS-ng through rquickjs, TypeScript
stripped by oxc. It grows toward the center of the stack: the runtime under Pulsar apps,
the server side, sync and storage.

How it grows: [docs/plan.md](docs/plan.md).

## Using it

```
cargo build --release
target/release/nerv run script.ts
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
the `code` (`ECONNREFUSED`, `ENOTFOUND`, ...). There is no `AbortSignal` yet: QuickJS has no
`AbortController`, so a request cannot be cancelled or given a timeout.
