import { cancellableOp, op, opSync } from "nerv:internal/ops"
import * as files from "nerv:fs"
import { Buffer } from "node:buffer"
import { EventEmitter } from "node:events"
import { dirname, resolve } from "node:path"

// Node's fs over nerv's file calls, in its three styles: `readFileSync` blocks as it does
// in Node, `fs.promises` and the callbacks go through the event loop. Streams are `createReadStream` only.

const toPath = (path) => {
  if (typeof path === "string") return path

  // The bytes of a name that is not UTF-8 go to the system as they are, as in Node.
  if (path instanceof Uint8Array) return path

  if (typeof path?.href === "string" && path.protocol === "file:") return decodeURIComponent(path.pathname)

  throw Object.assign(new TypeError('The "path" argument must be of type string or an instance of Buffer or URL'), {
    code: "ERR_INVALID_ARG_TYPE",
  })
}

const encodingOf = (options) => {
  if (typeof options === "string") return options

  return options?.encoding ?? null
}

// What both readFile styles give: a string in the encoding, or a Buffer over the bytes read.
const decoded = (bytes, encoding) => {
  const buffer = Buffer.from(bytes.buffer, bytes.byteOffset, bytes.byteLength)

  return encoding ? buffer.toString(encoding) : buffer
}

// The op and arguments of a write: text goes over as UTF-8, everything else as bytes.
const writeCall = (data, options, append) => {
  const encoding = encodingOf(options) ?? "utf8"

  if (typeof data === "string" && (encoding === "utf8" || encoding === "utf-8") && !append) {
    return ["fs.writeText", data]
  }

  const bytes = typeof data === "string" ? Buffer.from(data, encoding) : data

  if (!(bytes instanceof Uint8Array)) {
    throw Object.assign(new TypeError('The "data" argument must be of type string or an instance of Buffer, TypedArray, or DataView'), {
      code: "ERR_INVALID_ARG_TYPE",
    })
  }

  return [append ? "fs.appendText" : "fs.writeBytes", bytes]
}

export class Stats {
  #kind

  constructor(raw) {
    this.#kind = raw
    this.dev = 0
    this.ino = 0
    this.mode = raw.mode
    this.nlink = 1
    this.uid = 0
    this.gid = 0
    this.size = raw.size
    this.blksize = 4096
    this.blocks = Math.ceil(raw.size / 512)
    this.atimeMs = raw.atimeMs
    this.mtimeMs = raw.mtimeMs
    // nerv does not read ctime; the last change is at least the last write.
    this.ctimeMs = raw.mtimeMs
    this.birthtimeMs = raw.birthtimeMs ?? raw.mtimeMs
    this.atime = new Date(this.atimeMs)
    this.mtime = new Date(this.mtimeMs)
    this.ctime = new Date(this.ctimeMs)
    this.birthtime = new Date(this.birthtimeMs)
  }

  isFile() {
    return this.#kind.isFile
  }

  isDirectory() {
    return this.#kind.isDirectory
  }

  isSymbolicLink() {
    return this.#kind.isSymlink
  }

  isFIFO() {
    return !this.#kind.isFile && !this.#kind.isDirectory && !this.#kind.isSymlink
  }

  isSocket() {
    return false
  }

  isBlockDevice() {
    return false
  }

  isCharacterDevice() {
    return false
  }
}

export class Dirent {
  #entry

  constructor(entry, parentPath) {
    this.#entry = entry
    this.name = entry.name
    this.parentPath = parentPath
    this.path = parentPath
  }

  isFile() {
    return this.#entry.isFile
  }

  isDirectory() {
    return this.#entry.isDirectory
  }

  isSymbolicLink() {
    return this.#entry.isSymlink
  }
}

const entries = (raw, path, options) => {
  if (options?.withFileTypes) return raw.map((entry) => new Dirent(entry, path))

  return raw.map((entry) => entry.name)
}

// The topmost directory a recursive mkdir will make, which Node gives back; undefined when
// the directory is there already.
const firstMissing = (path, exists) => {
  let first

  for (let dir = resolve(path); !exists(dir); dir = dirname(dir)) {
    first = dir

    if (dir === "/") break
  }

  return first
}

const missing = (error) => error?.code === "ENOENT" || error?.code === "ENOTDIR"

export const constants = { F_OK: 0, R_OK: 4, W_OK: 2, X_OK: 1, COPYFILE_EXCL: 1 }

// The `*Sync` functions: each one is a single file call answered at once.

export const readFileSync = (path, options = undefined) => {
  const encoding = encodingOf(options)

  if (encoding === "utf8" || encoding === "utf-8") return opSync("fs.readText", toPath(path))

  return decoded(opSync("fs.readBytes", toPath(path)), encoding)
}

// Node gives `mode` to a file it makes; one that was there keeps its own.
const modeOf = (options) => (typeof options === "object" && options?.mode !== undefined ? Number(options.mode) : undefined)

export const writeFileSync = (path, data, options = undefined) => {
  const [op, payload] = writeCall(data, options, false)
  const mode = modeOf(options)
  const fresh = mode !== undefined && !existsSync(path)

  opSync(op, toPath(path), payload)

  if (fresh) opSync("fs.chmod", toPath(path), mode)
}

export const chmodSync = (path, mode) => {
  opSync("fs.chmod", toPath(path), typeof mode === "string" ? parseInt(mode, 8) : Number(mode))
}

export const appendFileSync = (path, data, options = undefined) => {
  const [op, payload] = writeCall(data, options, true)

  opSync(op, toPath(path), payload)
}

export const existsSync = (path) => {
  try {
    return opSync("fs.exists", toPath(path))
  } catch {
    // A path that is not even a path does not exist; Node answers false too.
    return false
  }
}

const statWith = (op) => (path, options = undefined) => {
  try {
    return new Stats(opSync(op, toPath(path)))
  } catch (error) {
    if (options?.throwIfNoEntry === false && missing(error)) return undefined

    throw error
  }
}

export const statSync = statWith("fs.stat")

export const lstatSync = statWith("fs.lstat")

export const readdirSync = (path, options = undefined) => {
  return entries(opSync("fs.readDir", toPath(path)), toPath(path), options)
}

export const mkdirSync = (path, options = undefined) => {
  const recursive = typeof options === "object" && Boolean(options?.recursive)
  const first = recursive ? firstMissing(toPath(path), existsSync) : undefined
  const mode = typeof options === "number" ? options : modeOf(options)

  opSync("fs.mkdir", toPath(path), recursive)

  if (mode !== undefined) opSync("fs.chmod", toPath(path), mode)

  return first
}

export const rmSync = (path, options = undefined) => {
  try {
    opSync("fs.remove", toPath(path), Boolean(options?.recursive))
  } catch (error) {
    if (options?.force && missing(error)) return

    throw error
  }
}

export const unlinkSync = (path) => opSync("fs.remove", toPath(path), false)

export const rmdirSync = (path, options = undefined) => opSync("fs.remove", toPath(path), Boolean(options?.recursive))

export const renameSync = (from, to) => opSync("fs.rename", toPath(from), toPath(to))

export const copyFileSync = (from, to) => opSync("fs.copyFile", toPath(from), toPath(to))

export const realpathSync = (path) => opSync("fs.realPath", toPath(path))

realpathSync.native = realpathSync

export const symlinkSync = (target, path, _type = undefined) => opSync("fs.symlink", toPath(target), toPath(path))

export const readlinkSync = (path) => opSync("fs.readLink", toPath(path))

const fail = (code, message) => Object.assign(new Error(`${code}: ${message}`), { code })

// Node's recursive copy, in the same single calls as the other Sync functions.
export const cpSync = (source, destination, options = {}) => {
  const from = resolve(toPath(source))
  const to = resolve(toPath(destination))
  const { recursive = false, force = true, errorOnExist = false, filter, dereference = false, verbatimSymlinks = false } = options

  const copy = (src, dst) => {
    if (filter && !filter(src, dst)) return

    const info = dereference ? statSync(src) : lstatSync(src)

    if (info.isDirectory()) {
      if (!recursive) throw fail("ERR_FS_EISDIR", `Recursive option is not enabled, cannot copy a directory: ${src}`)

      mkdirSync(dst, { recursive: true })

      for (const name of readdirSync(src)) copy(`${src}/${name}`, `${dst}/${name}`)

      return
    }

    if (lstatSync(dst, { throwIfNoEntry: false })) {
      if (errorOnExist && !force) throw fail("ERR_FS_CP_EEXIST", `Target already exists: ${dst}`)

      if (!force) return

      unlinkSync(dst)
    }

    if (info.isSymbolicLink()) {
      const target = readlinkSync(src)

      symlinkSync(verbatimSymlinks ? target : resolve(dirname(src), target), dst)

      return
    }

    copyFileSync(src, dst)
  }

  if (!lstatSync(from, { throwIfNoEntry: false })) {
    throw Object.assign(new Error(`ENOENT: no such file or directory, lstat '${from}'`), { code: "ENOENT" })
  }

  if (from === to) throw fail("ERR_FS_CP_EINVAL", `src and dest cannot be the same ${to}`)

  if (to.startsWith(`${from}/`)) {
    throw fail("ERR_FS_CP_EINVAL", `Cannot copy ${from} to a subdirectory of self ${to}`)
  }

  copy(from, to)
}

// A pattern's segments against names: `*` and `?` inside a segment, `**` for any depth.
const segmentMatcher = (segment) => {
  const source = segment.replace(/[.+^${}()|[\]\\]/g, "\\$&").replace(/\*/g, "[^/]*").replace(/\?/g, "[^/]")

  return new RegExp(`^${source}$`)
}

export const globSync = (pattern, options = {}) => {
  const base = resolve(options.cwd === undefined ? "." : toPath(options.cwd))
  const found = new Set()

  const walk = (dir, segments, shown, prefix) => {
    if (segments.length === 0) {
      found.add(prefix + shown)

      return
    }

    const [head, ...rest] = segments
    const join = (name) => (shown === "" ? name : `${shown}/${name}`)

    let names

    try {
      names = readdirSync(dir || "/", { withFileTypes: true })
    } catch {
      // Not a directory or not readable: nothing there to match.
      return
    }

    if (head === "**") {
      walk(dir, rest, shown, prefix)

      for (const entry of names) {
        if (entry.isDirectory()) walk(`${dir}/${entry.name}`, segments, join(entry.name), prefix)
      }

      return
    }

    const matcher = segmentMatcher(head)

    for (const entry of names) {
      if (!matcher.test(entry.name) || (entry.name.startsWith(".") && !head.startsWith("."))) continue

      walk(`${dir}/${entry.name}`, rest, join(entry.name), prefix)
    }
  }

  for (const one of [pattern].flat()) {
    const absolute = one.startsWith("/")
    const segments = one.split("/").filter((segment) => segment !== "" && segment !== ".")

    if (absolute) walk("", segments, "", "/")
    else walk(base, segments, "", "")
  }

  return [...found]
}

const milliseconds = (time) => (time instanceof Date ? time.getTime() : Number(time) * 1000)

export const utimesSync = (path, atime, mtime) => {
  opSync("fs.setTimes", toPath(path), milliseconds(atime), milliseconds(mtime))
}

const SUFFIX = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789"

// Six random characters after the prefix, as Node adds; a name taken already is drawn again.
const tempName = (prefix) => {
  const bytes = opSync("crypto.random", 6)

  return `${toPath(prefix)}${Array.from(bytes, (byte) => SUFFIX[byte % SUFFIX.length]).join("")}`
}

export const mkdtempSync = (prefix) => {
  for (;;) {
    const path = tempName(prefix)

    try {
      opSync("fs.mkdir", path, false)

      return path
    } catch (error) {
      if (error.code !== "EEXIST") throw error
    }
  }
}

export const accessSync = (path, _mode = constants.F_OK) => {
  // Being there is all nerv checks; the rights come with the call that uses the file.
  opSync("fs.stat", toPath(path))
}

// The promise style, as `fs.promises` and `node:fs/promises`.

// Files opened for reading by number. Each read asks the system for the bytes at an offset,
// so nothing but the path and the position is kept here.
const descriptors = new Map()

let nextDescriptor = 20

const badDescriptor = (call) => fail("EBADF", `bad file descriptor, ${call}`)

const readFlags = (flags) => {
  if (flags === undefined || flags === "r" || flags === "rs" || flags === "sr" || flags === 0) return

  throw fail("ENOSYS", `opening a file for anything but reading is not supported here, open`)
}

const register = (path) => {
  const fd = nextDescriptor++

  descriptors.set(fd, { path, position: 0 })

  return fd
}

const lookup = (fd, call) => {
  const entry = descriptors.get(fd)

  if (entry === undefined) throw badDescriptor(call)

  return entry
}

// What readSync and the handle's read take after the buffer: the arguments in one of Node's
// shapes, as an offset, a length and a position (null for the current one).
const readArguments = (buffer, offsetOrOptions, length, position) => {
  if (!(buffer instanceof Uint8Array)) {
    throw Object.assign(new TypeError('The "buffer" argument must be an instance of Buffer, TypedArray, or DataView'), {
      code: "ERR_INVALID_ARG_TYPE",
    })
  }

  const options = offsetOrOptions !== null && typeof offsetOrOptions === "object"
  const offset = (options ? offsetOrOptions.offset : offsetOrOptions) ?? 0
  const size = (options ? offsetOrOptions.length : length) ?? buffer.byteLength - offset
  const at = options ? offsetOrOptions.position : position

  if (offset < 0 || offset > buffer.byteLength) {
    throw Object.assign(new RangeError(`The value of "offset" is out of range. It must be >= 0 && <= ${buffer.byteLength}. Received ${offset}`), {
      code: "ERR_OUT_OF_RANGE",
    })
  }

  if (size < 0 || offset + size > buffer.byteLength) {
    throw Object.assign(new RangeError(`The value of "length" is out of range. It must be >= 0 && <= ${buffer.byteLength - offset}. Received ${size}`), {
      code: "ERR_OUT_OF_RANGE",
    })
  }

  return { offset, size, at: at === null || at === undefined || at < 0 ? null : Number(at) }
}

const MAX_PIECE = 16 * 1024 * 1024

const fill = (buffer, offset, bytes) => {
  buffer.set(bytes, offset)

  return bytes.length
}

export const openSync = (path, flags = undefined, _mode = undefined) => {
  readFlags(flags)
  opSync("fs.readAt", toPath(path), 0, 0)

  return register(toPath(path))
}

export const closeSync = (fd) => {
  if (!descriptors.delete(fd)) throw badDescriptor("close")
}

/** Reads into `buffer` and gives how many bytes came; from `position`, or from where the last read stopped. */
export const readSync = (fd, buffer, offsetOrOptions = undefined, length = undefined, position = undefined) => {
  const entry = lookup(fd, "read")
  const { offset, size, at } = readArguments(buffer, offsetOrOptions, length, position)

  let read = 0

  for (let from = at ?? entry.position; read < size; ) {
    const bytes = opSync("fs.readAt", entry.path, from + read, Math.min(size - read, MAX_PIECE))

    if (bytes.length === 0) break

    fill(buffer, offset + read, bytes)
    read += bytes.length
  }

  if (at === null) entry.position += read

  return read
}

/** A file opened with `fs.promises.open`: read by pieces, closed when done. */
export class FileHandle {
  #fd

  constructor(fd) {
    this.#fd = fd
  }

  get fd() {
    return this.#fd
  }

  async read(bufferOrOptions = undefined, offsetOrOptions = undefined, length = undefined, position = undefined) {
    const entry = lookup(this.#fd, "read")
    const given = bufferOrOptions instanceof Uint8Array
    const settings = given ? undefined : bufferOrOptions
    const buffer = given ? bufferOrOptions : (settings?.buffer ?? Buffer.alloc(16384))
    const { offset, size, at } = given
      ? readArguments(buffer, offsetOrOptions, length, position)
      : readArguments(buffer, settings ?? {}, undefined, undefined)

    let read = 0

    for (let from = at ?? entry.position; read < size; ) {
      const bytes = await files.readAt(entry.path, from + read, Math.min(size - read, MAX_PIECE))

      if (bytes.length === 0) break

      fill(buffer, offset + read, bytes)
      read += bytes.length
    }

    if (at === null) entry.position += read

    return { bytesRead: read, buffer }
  }

  async readFile(options = undefined) {
    const entry = lookup(this.#fd, "read")
    const encoding = encodingOf(options)
    const bytes = await files.readRange(entry.path, entry.position, Infinity)

    entry.position += bytes.length

    return decoded(bytes, encoding)
  }

  async stat() {
    return new Stats(await files.stat(lookup(this.#fd, "fstat").path))
  }

  async close() {
    descriptors.delete(this.#fd)
  }

  [Symbol.asyncDispose]() {
    return this.close()
  }
}

// Node's open flags as nerv's six booleans of fs.open: read, write, append, create,
// truncate, createNew. The `s` of a sync variant reads as its base; `x` makes it exclusive.
const openFlags = (flags) => {
  const name = typeof flags === "string" ? flags : "r"
  const exclusive = name.includes("x")
  const base = name.replaceAll(/[+xs]/g, "")

  if (base === "r") return { read: true }
  if (base === "r+") return { read: true, write: true }
  if (base === "w") return { write: true, create: true, truncate: true, createNew: exclusive }
  if (base === "w+") return { read: true, write: true, create: true, truncate: true, createNew: exclusive }
  if (base === "a") return { append: true, create: true, createNew: exclusive }
  if (base === "a+") return { read: true, append: true, create: true, createNew: exclusive }

  throw Object.assign(new RangeError(`invalid argument, flags: "${name}"`), { code: "ERR_INVALID_ARG_VALUE" })
}

/** A file opened for writing: writes go on from the cursor, `sync` reaches the disk. */
class WriteHandle {
  #id
  #path
  #fd

  constructor(id, path) {
    this.#id = id
    this.#path = path
    this.#fd = register(path)
  }

  get fd() {
    return this.#fd
  }

  // Positional writes are not here yet; a write goes on from the cursor.
  async write(data, offsetOrPosition = null, lengthOrEncoding = undefined, position = undefined) {
    let bytes
    let at = null

    if (typeof data === "string") {
      at = offsetOrPosition
      bytes = Buffer.from(data, lengthOrEncoding ?? "utf8")
    } else {
      const offset = offsetOrPosition ?? 0
      const size = lengthOrEncoding ?? Math.max(data.byteLength - offset, 0)

      at = position
      bytes = data.subarray(offset, offset + size)
    }

    if (at !== null && at !== undefined && at !== 0) {
      throw Object.assign(new RangeError(`writing at a position is not supported here, write`), { code: "ESPIPE" })
    }

    await op("res.write", this.#id, bytes)

    return { bytesWritten: bytes.length, buffer: bytes }
  }

  async writeFile(data, options = undefined) {
    const encoding = encodingOf(options)

    if (typeof data === "string") {
      await op("res.write", this.#id, Buffer.from(data, encoding ?? "utf8"))

      return
    }

    if (!(data instanceof Uint8Array)) {
      throw Object.assign(new TypeError('The "data" argument must be of type string or an instance of Buffer, TypedArray, or DataView'), {
        code: "ERR_INVALID_ARG_TYPE",
      })
    }

    await op("res.write", this.#id, data)
  }

  async read(bufferOrOptions = undefined, offsetOrOptions = undefined, length = undefined, position = undefined) {
    const entry = lookup(this.#fd, "read")
    const given = bufferOrOptions instanceof Uint8Array
    const settings = given ? undefined : bufferOrOptions
    const buffer = given ? bufferOrOptions : (settings?.buffer ?? Buffer.alloc(16384))
    const { offset, size, at } = given
      ? readArguments(buffer, offsetOrOptions, length, position)
      : readArguments(buffer, settings ?? {}, undefined, undefined)

    let read = 0

    for (let from = at ?? entry.position; read < size; ) {
      const bytes = await files.readAt(entry.path, from + read, Math.min(size - read, MAX_PIECE))

      if (bytes.length === 0) break

      fill(buffer, offset + read, bytes)
      read += bytes.length
    }

    if (at === null) entry.position += read

    return { bytesRead: read, buffer }
  }

  async readFile(options = undefined) {
    const entry = lookup(this.#fd, "read")
    const bytes = await files.readRange(entry.path, entry.position, Infinity)

    entry.position += bytes.length

    return decoded(bytes, encodingOf(options))
  }

  async stat() {
    return new Stats(await files.stat(lookup(this.#fd, "fstat").path))
  }

  async sync() {
    await op("fs.sync", this.#id)
  }

  async close() {
    descriptors.delete(this.#fd)
    await op("res.close", this.#id)
  }

  [Symbol.asyncDispose]() {
    return this.close()
  }
}

const openHandle = async (path, flags = undefined, _mode = undefined) => {
  const options = openFlags(flags)
  const target = toPath(path)

  if (!options.write && !options.append) {
    readFlags(flags)
    await files.readAt(target, 0, 0)

    return new FileHandle(register(target))
  }

  const booleans = [options.read, options.write, options.append, options.create, options.truncate, options.createNew]
  const id = await op("fs.open", target, ...booleans.map(Boolean))

  return new WriteHandle(id, target)
}

export const promises = {
  open: openHandle,
  readFile: async (path, options = undefined) => {
    const encoding = encodingOf(options)

    if (encoding === "utf8" || encoding === "utf-8") return files.readText(toPath(path))

    return decoded(await files.readBytes(toPath(path)), encoding)
  },
  writeFile: async (path, data, options = undefined) => {
    const [op, payload] = writeCall(data, options, false)
    const mode = modeOf(options)
    const fresh = mode !== undefined && !(await files.exists(toPath(path)))

    await (op === "fs.writeText" ? files.writeText(toPath(path), payload) : files.writeBytes(toPath(path), payload))

    if (fresh) await promises.chmod(path, mode)
  },
  chmod: async (path, mode) => {
    await op("fs.chmod", toPath(path), typeof mode === "string" ? parseInt(mode, 8) : Number(mode))
  },
  appendFile: async (path, data, options = undefined) => {
    const [, payload] = writeCall(data, options, true)

    await files.appendText(toPath(path), payload)
  },
  stat: async (path) => new Stats(await files.stat(toPath(path))),
  lstat: async (path) => new Stats(await files.lstat(toPath(path))),
  readdir: async (path, options = undefined) => entries(await files.readDir(toPath(path)), toPath(path), options),
  mkdir: async (path, options = undefined) => {
    const recursive = typeof options === "object" && Boolean(options?.recursive)
    const first = recursive ? firstMissing(toPath(path), existsSync) : undefined

    await files.mkdir(toPath(path), { recursive })

    return first
  },
  rm: async (path, options = undefined) => {
    try {
      await files.remove(toPath(path), { recursive: Boolean(options?.recursive) })
    } catch (error) {
      if (options?.force && missing(error)) return

      throw error
    }
  },
  unlink: (path) => files.remove(toPath(path)),
  rmdir: (path, options = undefined) => files.remove(toPath(path), { recursive: Boolean(options?.recursive) }),
  rename: (from, to) => files.rename(toPath(from), toPath(to)),
  copyFile: (from, to) => files.copyFile(toPath(from), toPath(to)),
  symlink: (target, path) => files.symlink(toPath(target), toPath(path)),
  readlink: (path) => files.readLink(toPath(path)),
  cp: async (source, destination, options = undefined) => cpSync(source, destination, options),
  realpath: (path) => files.realPath(toPath(path)),
  utimes: (path, atime, mtime) => files.setTimes(toPath(path), milliseconds(atime), milliseconds(mtime)),
  access: async (path) => {
    await files.stat(toPath(path))
  },
  mkdtemp: async (prefix) => {
    for (;;) {
      const path = tempName(prefix)

      try {
        await files.mkdir(path)

        return path
      } catch (error) {
        if (error.code !== "EEXIST") throw error
      }
    }
  },
  constants,
}

// The callback style: the promise one, answered through a callback.
const callback = (call) => (...args) => {
  const done = args.pop()

  if (typeof done !== "function") {
    throw Object.assign(new TypeError('The "cb" argument must be of type function'), { code: "ERR_INVALID_ARG_TYPE" })
  }

  call(...args).then(
    (value) => done(null, value),
    (error) => done(error),
  )
}

export const readFile = callback(promises.readFile)
export const writeFile = callback(promises.writeFile)
export const appendFile = callback(promises.appendFile)
export const stat = callback(promises.stat)
export const lstat = callback(promises.lstat)
export const readdir = callback(promises.readdir)
export const mkdir = callback(promises.mkdir)
export const rm = callback(promises.rm)
export const unlink = callback(promises.unlink)
export const rmdir = callback(promises.rmdir)
export const rename = callback(promises.rename)
export const copyFile = callback(promises.copyFile)
export const realpath = callback(promises.realpath)
export const symlink = callback(promises.symlink)
export const readlink = callback(promises.readlink)
export const cp = callback(promises.cp)
export const utimes = callback(promises.utimes)
export const access = callback(promises.access)
export const mkdtemp = callback(promises.mkdtemp)
export const chmod = callback(promises.chmod)

// Watching, on Linux's inotify. The runtime holds the watcher; one op at a time waits for
// its next batch of `[eventType, filename]` pairs, so an open watcher keeps the program
// alive and cancelling that op lets it end.
const abortError = () => {
  return Object.assign(new Error("The operation was aborted"), { name: "AbortError", code: "ABORT_ERR" })
}

const openWatch = (path, options, onEvents, onError) => {
  const target = typeof path === "string" ? resolve(path) : toPath(path)
  const id = opSync("fs.watch", target, options.recursive === true)

  let cancel = null
  let closed = false
  let paused = false

  const listen = async () => {
    while (!closed && !paused) {
      const waiting = cancellableOp("fs.watchNext", id)

      cancel = waiting.cancel

      let events

      try {
        events = await waiting.promise
      } catch (error) {
        cancel = null

        if (!closed) onError(error)

        return
      }

      cancel = null
      onEvents(events)
    }
  }

  void listen()

  return {
    close: () => {
      if (closed) return

      closed = true
      cancel?.()
      void op("res.close", id)
    },
    ref: () => {
      if (!paused) return

      paused = false
      void listen()
    },
    // Events that come while it is unref'd wait in the system until `ref()`.
    unref: () => {
      paused = true
      cancel?.()
      cancel = null
    },
  }
}

const watchOptions = (options) => {
  if (typeof options === "string") return { encoding: options }

  return options ?? {}
}

const named = (filename, encoding) => {
  if (encoding === "buffer") return Buffer.from(filename)

  return filename
}

export class FSWatcher extends EventEmitter {
  #watch = null

  /** Starts watching `path`; throws as Node does when it is not there. */
  start(path, options) {
    const { encoding, signal } = options

    this.#watch = openWatch(
      path,
      options,
      (events) => {
        for (const [eventType, filename] of events) this.emit("change", eventType, named(filename, encoding))
      },
      (error) => {
        this.emit("error", error)
        this.close()
      },
    )

    if (options.persistent === false) this.#watch.unref()

    if (!signal) return

    if (signal.aborted) return this.close()

    signal.addEventListener("abort", () => this.close(), { once: true })
  }

  close() {
    if (!this.#watch) return

    this.#watch.close()
    this.#watch = null
    this.emit("close")
  }

  ref() {
    this.#watch?.ref()

    return this
  }

  unref() {
    this.#watch?.unref()

    return this
  }
}

/** Watches a file or directory; `recursive` also watches what is made below it. */
export const watch = (path, options = {}, listener = undefined) => {
  if (typeof options === "function") return watch(path, {}, options)

  const watcher = new FSWatcher()

  if (listener) watcher.on("change", listener)

  watcher.start(path, watchOptions(options))

  return watcher
}

promises.watch = async function* (path, options = {}) {
  const { encoding, signal } = watchOptions(options)
  const queue = []

  let wake = null
  let failure = null
  let aborted = false

  const poke = () => {
    wake?.()
    wake = null
  }

  const watcher = openWatch(
    path,
    watchOptions(options),
    (events) => {
      queue.push(...events)
      poke()
    },
    (error) => {
      failure = error
      poke()
    },
  )
  const abort = () => {
    aborted = true
    poke()
  }

  if (signal?.aborted) abort()

  signal?.addEventListener("abort", abort, { once: true })

  try {
    while (true) {
      if (aborted) throw abortError()

      if (failure) throw failure

      if (queue.length === 0) {
        await new Promise((resolve) => {
          wake = resolve
        })

        continue
      }

      const [eventType, filename] = queue.shift()

      yield { eventType, filename: named(filename, encoding) }
    }
  } finally {
    signal?.removeEventListener("abort", abort)
    watcher.close()
  }
}

const STREAM_CHUNK = 64 * 1024

const rangeError = (name, value) => {
  return Object.assign(new RangeError(`The value of "${name}" is out of range. Received ${value}`), { code: "ERR_OUT_OF_RANGE" })
}

/**
 * A file read as a stream, as Node's fs.ReadStream: `data`, `end`, `close` and `error`
 * events, `pipe`, async iteration, `destroy`. Only `start` to `end` (inclusive) is read, a
 * `highWaterMark` of bytes at a time. There is no `readable` event.
 */
export class ReadStream extends EventEmitter {
  #handle = null
  #position
  #last
  #size
  #decoder = null
  #flowing = false
  #running = false
  #opening = null
  #ended = false

  constructor(path, options = undefined) {
    super()

    const settings = typeof options === "string" ? { encoding: options } : (options ?? {})

    this.path = toPath(path)
    this.start = settings.start
    this.end = settings.end ?? Infinity
    this.bytesRead = 0
    this.destroyed = false
    this.readable = true
    this.pending = true
    this.#position = settings.start ?? 0
    this.#last = this.end
    this.#size = settings.highWaterMark ?? STREAM_CHUNK

    if (this.#position > this.#last) throw rangeError("start", this.#position)

    if (settings.encoding) this.setEncoding(settings.encoding)

    // Opened once the caller had the chance to listen, as Node does.
    queueMicrotask(() => void this.#open())
  }

  get readableFlowing() {
    return this.#flowing
  }

  setEncoding(encoding) {
    this.#decoder = encoding === "utf8" || encoding === "utf-8" ? new TextDecoder() : { encoding }

    return this
  }

  #text(bytes, final) {
    if (this.#decoder === null) return Buffer.from(bytes.buffer, bytes.byteOffset, bytes.byteLength)

    if (this.#decoder instanceof TextDecoder) return this.#decoder.decode(bytes, { stream: !final })

    return Buffer.from(bytes.buffer, bytes.byteOffset, bytes.byteLength).toString(this.#decoder.encoding)
  }

  #open() {
    this.#opening ??= files.open(this.path).then(
      (handle) => {
        if (this.destroyed) return void handle.close()

        this.#handle = handle
        this.fd = register(this.path)
        this.pending = false
        this.emit("open", this.fd)
        this.emit("ready")
      },
      (error) => this.destroy(error),
    )

    return this.#opening
  }

  // The next piece, or null at the end.
  async #next() {
    await this.#open()

    if (this.destroyed || this.#handle === null) return null

    const size = Math.min(this.#size, this.#last - this.#position + 1)
    const piece = size > 0 ? await this.#handle.read(size, this.#position) : null

    if (piece === null) return null

    this.#position += piece.length
    this.bytesRead += piece.length

    return piece
  }

  async #run() {
    if (this.#running) return

    this.#running = true

    try {
      while (this.#flowing && !this.destroyed) {
        const piece = await this.#next()

        if (this.destroyed) return

        if (piece === null) return this.#finish()

        this.emit("data", this.#text(piece, false))
      }
    } catch (error) {
      this.destroy(error)
    } finally {
      this.#running = false
    }
  }

  #finish() {
    if (this.#ended) return

    this.#ended = true
    this.readable = false

    const rest = this.#decoder instanceof TextDecoder ? this.#decoder.decode() : ""

    if (rest !== "") this.emit("data", rest)

    this.emit("end")
    this.destroy()
  }

  on(event, listener) {
    super.on(event, listener)

    if (event === "data" && !this.#flowing) this.resume()

    return this
  }

  addListener(event, listener) {
    return this.on(event, listener)
  }

  pause() {
    this.#flowing = false

    return this
  }

  resume() {
    this.#flowing = true
    void this.#run()

    return this
  }

  pipe(destination, options = undefined) {
    this.on("data", (chunk) => {
      if (destination.write(chunk) === false) {
        this.pause()
        destination.once("drain", () => this.resume())
      }
    })

    if (options?.end !== false) this.once("end", () => destination.end())

    return destination
  }

  async *[Symbol.asyncIterator]() {
    try {
      for (;;) {
        const piece = await this.#next()

        if (piece === null) return

        yield this.#text(piece, false)
      }
    } finally {
      this.destroy()
    }
  }

  destroy(error = undefined) {
    if (this.destroyed) return this

    this.destroyed = true
    this.readable = false
    descriptors.delete(this.fd)

    void (async () => {
      try {
        await this.#handle?.close()
      } catch {
        // The file is going away either way; the stream's own error, if any, is the news.
      }

      if (error) this.emit("error", error)

      this.emit("close")
    })()

    return this
  }

  close(done = undefined) {
    if (done) this.once("close", done)

    return this.destroy()
  }
}

export const createReadStream = (path, options = undefined) => new ReadStream(path, options)

// Deprecated in Node and kept there: the callback gets only a boolean.
export const exists = (path, done) => {
  files.exists(toPath(path)).then(done, () => done(false))
}

export default {
  constants,
  Stats,
  Dirent,
  readFileSync,
  writeFileSync,
  appendFileSync,
  existsSync,
  statSync,
  lstatSync,
  readdirSync,
  mkdirSync,
  rmSync,
  unlinkSync,
  rmdirSync,
  renameSync,
  copyFileSync,
  symlinkSync,
  readlinkSync,
  cpSync,
  globSync,
  realpathSync,
  utimesSync,
  accessSync,
  mkdtempSync,
  chmodSync,
  openSync,
  closeSync,
  readSync,
  createReadStream,
  ReadStream,
  promises,
  readFile,
  writeFile,
  appendFile,
  stat,
  lstat,
  readdir,
  mkdir,
  rm,
  unlink,
  rmdir,
  rename,
  copyFile,
  symlink,
  readlink,
  cp,
  realpath,
  utimes,
  access,
  mkdtemp,
  chmod,
  exists,
  watch,
}
