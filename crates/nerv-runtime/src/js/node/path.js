import { opSync } from "nerv:internal/ops"

// Node's `path` for POSIX paths, following its algorithms, so results match it to the
// character. `path.win32` is the same object: Windows paths are not handled yet.

const check = (value, name = "path") => {
  if (typeof value !== "string") {
    throw Object.assign(new TypeError(`The "${name}" argument must be of type string`), {
      code: "ERR_INVALID_ARG_TYPE",
    })
  }
}

// Resolves `.` and `..` in a path without its leading slash; `..` that climbs past the
// start is kept unless the path is absolute.
const normalizeString = (path, allowAboveRoot) => {
  const parts = []

  for (const part of path.split("/")) {
    if (part === "" || part === ".") continue

    if (part !== "..") {
      parts.push(part)
      continue
    }

    if (parts.length > 0 && parts.at(-1) !== "..") {
      parts.pop()
      continue
    }

    if (allowAboveRoot) parts.push("..")
  }

  return parts.join("/")
}

export const sep = "/"

export const delimiter = ":"

export const isAbsolute = (path) => {
  check(path)

  return path.startsWith("/")
}

export const normalize = (path) => {
  check(path)

  if (path === "") return "."

  const absolute = path.startsWith("/")
  const trailing = path.endsWith("/")

  let normalized = normalizeString(path, !absolute)

  if (normalized === "" && !absolute) normalized = "."

  if (normalized !== "" && trailing) normalized += "/"

  return absolute ? `/${normalized}` : normalized
}

export const join = (...paths) => {
  for (const path of paths) check(path)

  const joined = paths.filter((path) => path !== "").join("/")

  return joined === "" ? "." : normalize(joined)
}

export const resolve = (...paths) => {
  let resolved = ""
  let absolute = false

  for (let index = paths.length - 1; index >= -1 && !absolute; index--) {
    const path = index >= 0 ? paths[index] : opSync("process.cwd")

    check(path, `paths[${index}]`)

    if (path === "") continue

    resolved = `${path}/${resolved}`
    absolute = path.startsWith("/")
  }

  const normalized = normalizeString(resolved, !absolute)

  if (absolute) return `/${normalized}`

  return normalized === "" ? "." : normalized
}

export const relative = (from, to) => {
  check(from, "from")
  check(to, "to")

  if (from === to) return ""

  const start = resolve(from).split("/").filter(Boolean)
  const end = resolve(to).split("/").filter(Boolean)

  let common = 0

  while (common < start.length && common < end.length && start[common] === end[common]) common++

  return [...start.slice(common).map(() => ".."), ...end.slice(common)].join("/")
}

export const dirname = (path) => {
  check(path)

  if (path === "") return "."

  const trimmed = path.replace(/\/+$/, "")

  if (trimmed === "") return "/"

  const slash = trimmed.lastIndexOf("/")

  if (slash === -1) return "."

  const dir = trimmed.slice(0, slash).replace(/\/+$/, "")

  return dir === "" ? "/" : dir
}

export const basename = (path, suffix = undefined) => {
  check(path)

  if (suffix !== undefined) check(suffix, "suffix")

  const trimmed = path.replace(/\/+$/, "")
  const base = trimmed.slice(trimmed.lastIndexOf("/") + 1)

  if (suffix !== undefined && suffix !== base && base.endsWith(suffix)) {
    return base.slice(0, base.length - suffix.length)
  }

  return base
}

// Node's own scan from the end: the last dot of the last name, unless the name is all dots
// up to it (`..`) or starts with it (`.bashrc`).
export const extname = (path) => {
  check(path)

  let startDot = -1
  let startPart = 0
  let end = -1
  let matchedSlash = true
  let preDotState = 0

  for (let index = path.length - 1; index >= 0; index--) {
    const character = path[index]

    if (character === "/") {
      if (!matchedSlash) {
        startPart = index + 1
        break
      }

      continue
    }

    if (end === -1) {
      matchedSlash = false
      end = index + 1
    }

    if (character === ".") {
      if (startDot === -1) {
        startDot = index
      } else if (preDotState !== 1) {
        preDotState = 1
      }
    } else if (startDot !== -1) {
      preDotState = -1
    }
  }

  const onlyDots = preDotState === 1 && startDot === end - 1 && startDot === startPart + 1

  if (startDot === -1 || end === -1 || preDotState === 0 || onlyDots) return ""

  return path.slice(startDot, end)
}

export const parse = (path) => {
  check(path)

  const root = path.startsWith("/") ? "/" : ""

  if (path === "" || path.replace(/\/+$/, "") === "") {
    return { root, dir: root, base: "", ext: "", name: "" }
  }

  const base = basename(path)
  const ext = extname(path)
  const dir = path.includes("/") ? dirname(path) : ""

  return { root, dir, base, ext, name: ext ? base.slice(0, -ext.length) : base }
}

export const format = (parts) => {
  if (parts === null || typeof parts !== "object") {
    throw Object.assign(new TypeError('The "pathObject" argument must be of type object'), {
      code: "ERR_INVALID_ARG_TYPE",
    })
  }

  const dir = parts.dir || parts.root
  const ext = parts.ext ? (parts.ext.startsWith(".") ? parts.ext : `.${parts.ext}`) : ""
  const base = parts.base || `${parts.name ?? ""}${ext}`

  if (!dir) return base

  return dir === parts.root ? `${dir}${base}` : `${dir}/${base}`
}

export const toNamespacedPath = (path) => path

const path = {
  sep,
  delimiter,
  isAbsolute,
  normalize,
  join,
  resolve,
  relative,
  dirname,
  basename,
  extname,
  parse,
  format,
  toNamespacedPath,
}

path.posix = path
path.win32 = path

export const posix = path

export const win32 = path

export default path
