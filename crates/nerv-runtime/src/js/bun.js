import { createHash } from "node:crypto"
import { Buffer } from "node:buffer"
import * as files from "nerv:fs"
import { args, env, execPath, scriptPath, spawn as spawnProgram, spawnSync as spawnProgramSync, stdin } from "nerv:process"
import { opSync } from "nerv:internal/ops"
import { serve } from "nerv:http"

// The part of Bun's global that code written for Bun reaches for, on nerv's own modules:
// files, writes, hashing and programs. It is there so such code runs unchanged; new code
// should import nerv's modules.

const TYPES = {
  txt: "text/plain;charset=utf-8",
  html: "text/html;charset=utf-8",
  css: "text/css;charset=utf-8",
  js: "text/javascript;charset=utf-8",
  json: "application/json;charset=utf-8",
  png: "image/png",
  jpg: "image/jpeg",
  jpeg: "image/jpeg",
  gif: "image/gif",
  webp: "image/webp",
  svg: "image/svg+xml",
  mp4: "video/mp4",
  webm: "video/webm",
  mp3: "audio/mpeg",
  pdf: "application/pdf",
}

const typeOf = (path) => TYPES[path.slice(path.lastIndexOf(".") + 1).toLowerCase()] ?? "application/octet-stream"

/** A file on disk that is read only when asked: Bun's BunFile. */
class BunFile {
  #path
  #type
  // The bytes a slice covers, both counted from the start of the file; null for the whole file.
  #range

  constructor(path, type, range = null) {
    this.#path = String(path)
    this.#type = type ?? typeOf(this.#path)
    this.#range = range
  }

  get name() {
    return this.#path
  }

  get type() {
    return this.#type
  }

  // Asked of the disk at once, as Bun does; 0 for a file that is not there.
  get size() {
    if (this.#range) return this.#range.end - this.#range.start

    try {
      return opSync("fs.stat", this.#path).size
    } catch {
      // A file that is not there has no bytes, which is what Bun says too.
      return 0
    }
  }

  get lastModified() {
    try {
      return opSync("fs.stat", this.#path).mtimeMs
    } catch {
      // As with `size`: a file that is not there was never changed.
      return 0
    }
  }

  async exists() {
    if (!(await files.exists(this.#path))) return false

    return (await files.stat(this.#path)).isFile
  }

  /**
   * The bytes from `start` up to `end` (exclusive) as a file of their own, read only when
   * asked. A negative index counts from the end, and both are clamped to the file as it is now.
   */
  slice(start = undefined, end = undefined, type = undefined) {
    const here = this.#range ?? { start: 0, end: this.size }
    const length = here.end - here.start
    const place = (index, fallback) => {
      if (index === undefined) return fallback

      const whole = Math.trunc(Number(index)) || 0

      return Math.min(Math.max(whole < 0 ? length + whole : whole, 0), length)
    }

    const from = place(start, 0)
    const to = Math.max(place(end, length), from)

    return new BunFile(this.#path, type === undefined ? this.#type : String(type), {
      start: here.start + from,
      end: here.start + to,
    })
  }

  /** The body of a Response or Request made of this file: its bytes as a stream. */
  [Symbol.for("nerv.fileBody")]() {
    return this.stream()
  }

  text() {
    if (this.#range) return this.bytes().then((bytes) => new TextDecoder().decode(bytes))

    return files.readText(this.#path)
  }

  async json() {
    return JSON.parse(await this.text())
  }

  bytes() {
    if (this.#range) return files.readRange(this.#path, this.#range.start, this.#range.end)

    return files.readBytes(this.#path)
  }

  async arrayBuffer() {
    const bytes = await this.bytes()

    return bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength)
  }

  stream() {
    return files.readStream(this.#path, this.#range ?? {})
  }

  async delete() {
    await files.remove(this.#path)
  }

  get [Symbol.toStringTag]() {
    return "BunFile"
  }
}

const bytesOf = async (data) => {
  if (data instanceof BunFile) return data.bytes()

  if (typeof data === "string") return new TextEncoder().encode(data)

  if (data instanceof Blob || data instanceof Response) return new Uint8Array(await data.arrayBuffer())

  if (data instanceof ArrayBuffer) return new Uint8Array(data)

  if (ArrayBuffer.isView(data)) return new Uint8Array(data.buffer, data.byteOffset, data.byteLength)

  throw new TypeError("Bun.write takes a string, bytes, a Blob, a Response or a BunFile")
}

/** Writes `data` to `destination` and gives how many bytes went; a file is copied as it is. */
const write = async (destination, data) => {
  const path = destination instanceof BunFile ? destination.name : String(destination)

  if (data instanceof BunFile && data.size === (await files.stat(data.name)).size) {
    await files.copyFile(data.name, path)

    return data.size
  }

  const bytes = await bytesOf(data)

  await files.writeBytes(path, bytes)

  return bytes.byteLength
}

class CryptoHasher {
  #hash

  constructor(algorithm) {
    this.algorithm = String(algorithm)
    this.#hash = createHash(this.algorithm)
  }

  update(data, encoding = undefined) {
    this.#hash.update(data instanceof ArrayBuffer ? new Uint8Array(data) : data, encoding)

    return this
  }

  digest(encoding = undefined) {
    return encoding ? this.#hash.digest(encoding) : new Uint8Array(this.#hash.digest())
  }
}

// `stdio: [in, out, err]` is the same as the three named options; a named one wins.
const withStdio = (options) => {
  const [stdin, stdout, stderr] = options.stdio ?? []

  return { ...options, stdin: options.stdin ?? stdin, stdout: options.stdout ?? stdout, stderr: options.stderr ?? stderr }
}

const commandOf = (command, options) => {
  const list = Array.isArray(command) ? command : command.cmd

  return [list, withStdio(Array.isArray(command) ? options : command)]
}

/** Bun.which: the first executable `name` is on the PATH (or the one given), or null. */
const which = (name, options = {}) => {
  const path = options.PATH ?? env.PATH ?? ""
  const cwd = options.cwd ?? globalThis.process?.cwd() ?? "/"
  const executable = (file) => {
    try {
      const info = opSync("fs.stat", file)

      return info.isFile && (info.mode & 0o111) !== 0
    } catch {
      // A missing or unreadable candidate is just not the program.
      return false
    }
  }

  if (name.includes("/")) {
    const file = name.startsWith("/") ? name : `${cwd}/${name}`

    return executable(file) ? file : null
  }

  for (const dir of path.split(":")) {
    if (dir === "") continue

    const file = `${dir.startsWith("/") ? dir : `${cwd}/${dir}`}/${name}`

    if (executable(file)) return file
  }

  return null
}

const STDIO = new Set(["pipe", "inherit", "ignore"])

const stdioOf = (value, fallback) => {
  if (value === null || value === undefined) return fallback

  return STDIO.has(value) ? value : "pipe"
}

/**
 * Bun.spawn: it returns at once, as in Bun; the program starts a moment later, so `pid` is
 * known once `exited` or a pipe has been touched. A Blob, a string or bytes as `stdin` is
 * written in and closed.
 */
const spawn = (command, maybeOptions = {}) => {
  const [list, options = {}] = commandOf(command, maybeOptions)
  const [program, ...rest] = list
  const input = options.stdin

  const started = spawnProgram(program, rest, {
    cwd: options.cwd,
    env: options.env,
    stdin: stdioOf(input, "ignore"),
    stdout: stdioOf(options.stdout, "pipe"),
    stderr: stdioOf(options.stderr, "inherit"),
  }).then(async (child) => {
    if (child.stdin && !STDIO.has(input)) {
      await child.stdin.write(await bytesOf(input))
      await child.stdin.end()
    }

    return child
  })

  const later = (pick) => {
    return new ReadableStream(
      {
        async start(controller) {
          const stream = pick(await started)

          if (!stream) {
            controller.close()

            return
          }

          for await (const piece of stream) controller.enqueue(piece)

          controller.close()
        },
      },
      { highWaterMark: 0 },
    )
  }

  let child = null

  void started.then((value) => {
    child = value
  }, () => {})

  return {
    get pid() {
      return child?.pid
    },
    stdout: stdioOf(options.stdout, "pipe") === "pipe" ? later((each) => each.stdout) : null,
    stderr: stdioOf(options.stderr, "inherit") === "pipe" ? later((each) => each.stderr) : null,
    exited: started.then((each) => each.exited),
    get exitCode() {
      return child?.exitCode ?? null
    },
    get signalCode() {
      return child?.signalCode ?? null
    },
    kill(signal) {
      // Sent at once when the program is running, so a script that exits right after has sent it.
      if (child) return child.kill(signal)

      void started.then((each) => each.kill(signal))
    },
  }
}

const spawnSync = (command, maybeOptions = {}) => {
  const [list, options = {}] = commandOf(command, maybeOptions)
  const [program, ...rest] = list
  const input = options.stdin
  const fed = typeof input === "string" || input instanceof Uint8Array ? input : input instanceof Blob ? input.bytesNow() : undefined

  const result = spawnProgramSync(program, rest, {
    cwd: options.cwd,
    env: options.env,
    stdout: stdioOf(options.stdout, "pipe"),
    stderr: stdioOf(options.stderr, "pipe"),
    input: fed,
  })

  const buffer = (bytes) => Buffer.from(bytes.buffer, bytes.byteOffset, bytes.byteLength)

  return {
    exitCode: result.code,
    signalCode: result.signal,
    success: result.code === 0,
    stdout: buffer(result.stdout),
    stderr: buffer(result.stderr),
  }
}

export const Bun = {
  version: "0.0.0-nerv",
  revision: "nerv",
  argv: [execPath, scriptPath, ...args],
  env: globalThis.process?.env ?? { ...env },
  main: scriptPath,
  file: (path, options = undefined) => new BunFile(path, options?.type),
  write,
  CryptoHasher,
  spawn,
  spawnSync,
  which,
  // nerv's server, which has Bun's shape: it returns at once with its port.
  serve,
  // Bun.stdin is a BunFile of the input; text, bytes, json and stream cover what is read.
  stdin: {
    text: () => stdin.text(),
    bytes: () => stdin.bytes(),
    json: async () => JSON.parse(await stdin.text()),
    stream: () => stdin.stream,
  },
  sleep: (ms) => new Promise((resolve) => setTimeout(resolve, ms instanceof Date ? ms - Date.now() : ms)),
  nanoseconds: () => Math.round(performance.now() * 1e6),
}

// `import { spawnSync } from "bun"` gives the same members as the global.
export const { version, revision, argv, main, file, sleep, nanoseconds } = Bun
export { write, spawn, spawnSync, which, serve, CryptoHasher }
export default Bun
