import { requireFrom } from "nerv:internal/commonjs"
import { opSync } from "nerv:internal/ops"

// Node's `module`: `createRequire`, for ES modules that load CommonJS, and the list of
// Node's own modules.

const NODE = [
  "assert", "async_hooks", "buffer", "child_process", "cluster", "console", "constants",
  "crypto", "dgram", "diagnostics_channel", "dns", "domain", "events", "fs", "fs/promises",
  "http", "http2", "https", "inspector", "module", "net", "os", "path", "perf_hooks",
  "process", "punycode", "querystring", "readline", "repl", "stream", "string_decoder",
  "timers", "tls", "trace_events", "tty", "url", "util", "v8", "vm", "wasi",
  "worker_threads", "zlib",
]

export const builtinModules = [...NODE]

export const isBuiltin = (name) => NODE.includes(String(name).replace(/^node:/, ""))

const pathOf = (from) => {
  const text = typeof from === "string" ? from : from.href

  if (text.startsWith("file:")) return decodeURIComponent(new URL(text).pathname)

  if (text.startsWith("/")) return text

  return `${opSync("process.cwd")}/${text}`
}

export const createRequire = (from) => requireFrom(pathOf(from))

export default { builtinModules, createRequire, isBuiltin }
