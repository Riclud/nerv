import { opSync } from "nerv:internal/ops"
import { evalScript, importSync } from "nerv:internal/script"

// CommonJS as Node runs it: a file is wrapped in a function of `exports`, `require`,
// `module`, `__filename` and `__dirname`, runs once on its first require, and every later
// require gets the same `module.exports`.

// Kept on the first line, so the lines of the file stay where they are in the stack.
const WRAP = "(function (exports, require, module, __filename, __dirname) {"

const cache = new Map()

const dirname = (path) => path.slice(0, path.lastIndexOf("/")) || "/"

/** A `require` that resolves from the file at `from`, as Node's `createRequire` makes. */
export const requireFrom = (from) => {
  const require = (specifier) => {
    const { path, kind } = opSync("module.require", from, String(specifier))

    if (kind === "json") return json(path)

    if (kind === "builtin" || kind === "module") return esModule(path)

    return load(path)
  }

  require.resolve = (specifier) => opSync("module.require", from, String(specifier)).path
  require.cache = Object.create(null)

  return require
}

// An ES module required gives its namespace, as in Node; Node's own modules give what
// require gives in Node, their default export.
const esModule = (name) => {
  const cached = cache.get(name)

  if (cached) return cached.exports

  const namespace = importSync(name)
  const exports = name.startsWith("node:") ? namespace.default : namespace

  cache.set(name, { id: name, filename: name, exports, loaded: true })

  return exports
}

const json = (path) => {
  const cached = cache.get(path)

  if (cached) return cached.exports

  const module = { id: path, filename: path, exports: JSON.parse(opSync("module.read", path)), loaded: true }

  cache.set(path, module)

  return module.exports
}

/** Runs the CommonJS file at `path` once and gives its `module.exports`. */
export const load = (path) => {
  const cached = cache.get(path)

  if (cached) return cached.exports

  const module = {
    id: path,
    filename: path,
    path: dirname(path),
    exports: {},
    loaded: false,
    children: [],
  }

  module.require = requireFrom(path)

  // In the cache before it runs, so a require cycle gets the exports made so far.
  cache.set(path, module)

  try {
    const run = evalScript(`${WRAP}${opSync("module.read", path)}\n})`, path)

    run.call(module.exports, module.exports, module.require, module, path, module.path)
  } catch (error) {
    cache.delete(path)
    throw error
  }

  module.loaded = true

  return module.exports
}
