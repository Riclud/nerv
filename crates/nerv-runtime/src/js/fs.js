import { op } from "nerv:internal/ops"

// A path is text, or the bytes of a name that is not UTF-8, which go to the system as they are.
const pathOf = (path) => (path instanceof Uint8Array ? path : String(path))

export const readText = (path) => op("fs.readText", pathOf(path))

export const readBytes = (path) => op("fs.readBytes", pathOf(path))

export const writeText = (path, text) => op("fs.writeText", pathOf(path), text)

export const writeBytes = (path, bytes) => op("fs.writeBytes", pathOf(path), bytes)

export const appendText = (path, text) => op("fs.appendText", pathOf(path), text)

export const stat = (path) => op("fs.stat", pathOf(path))

export const lstat = (path) => op("fs.lstat", pathOf(path))

export const readDir = (path) => op("fs.readDir", pathOf(path))

export const mkdir = (path, { recursive = false } = {}) => {
  return op("fs.mkdir", pathOf(path), Boolean(recursive))
}

export const remove = (path, { recursive = false } = {}) => {
  return op("fs.remove", pathOf(path), Boolean(recursive))
}

export const rename = (from, to) => op("fs.rename", pathOf(from), pathOf(to))

export const copyFile = (from, to) => op("fs.copyFile", pathOf(from), pathOf(to))

export const symlink = (target, path) => op("fs.symlink", pathOf(target), pathOf(path))

export const readLink = (path) => op("fs.readLink", pathOf(path))

export const exists = (path) => op("fs.exists", pathOf(path))

export const setTimes = (path, atimeMs, mtimeMs) => {
  return op("fs.setTimes", pathOf(path), atimeMs, mtimeMs)
}

export const realPath = (path) => op("fs.realPath", pathOf(path))

// How much a read takes when asked for no size, as Node's streams do.
const CHUNK = 64 * 1024

const CREATE = Symbol("create")

// A handle nobody closed is closed once it is collected, so a forgotten one does not keep
// the file open until the program ends.
const unclosed = new FinalizationRegistry((id) => void op("res.close", id))

/** An open file, read and written in pieces. Close it when done. */
export class FileHandle {
  #id
  #closed = false
  #readable = null

  constructor(token, id) {
    if (token !== CREATE) throw new TypeError("files are opened with open() or create()")

    this.#id = id
    unclosed.register(this, id, this)
  }

  /** Up to `size` bytes from where the last read stopped, or null at the end. */
  read(size = CHUNK) {
    return op("res.read", this.#id, size)
  }

  /** The rest of the file in one piece. */
  readAll() {
    return op("res.readAll", this.#id)
  }

  /** Writes all of a string (as UTF-8) or a Uint8Array. */
  write(data) {
    if (typeof data !== "string" && !(data instanceof Uint8Array)) {
      return Promise.reject(new TypeError("write takes a string or a Uint8Array"))
    }

    return op("res.write", this.#id, data)
  }

  async close() {
    if (this.#closed) return

    this.#closed = true
    unclosed.unregister(this)
    await op("res.close", this.#id)
  }

  /** The rest of the file as a stream of Uint8Arrays; the file closes when it ends. */
  get readable() {
    this.#readable ??= new ReadableStream(
      {
        pull: async (controller) => {
          const piece = await this.read()

          if (piece !== null) {
            controller.enqueue(piece)

            return
          }

          await this.close()
          controller.close()
        },
        cancel: () => this.close(),
      },
      { highWaterMark: 0 },
    )

    return this.#readable
  }

  [Symbol.asyncDispose]() {
    return this.close()
  }
}

/**
 * Opens a file for reading, or as the options say: `write`, `append`, `create` (when
 * missing), `truncate`, `createNew` (fail when it exists).
 */
export const open = async (path, options = {}) => {
  const {
    read = true,
    write = false,
    append = false,
    create = false,
    truncate = false,
    createNew = false,
  } = options ?? {}

  const flags = [read, write, append, create, truncate, createNew].map(Boolean)
  const id = await op("fs.open", pathOf(path), ...flags)

  return new FileHandle(CREATE, id)
}

/** Opens a file for writing, made empty or new. */
export const create = (path) => open(path, { read: false, write: true, create: true, truncate: true })

/** A file as a stream of Uint8Arrays, opened on the first read. */
export const readStream = (path) => {
  let file = null

  return new ReadableStream(
    {
      async pull(controller) {
        file ??= await open(path)

        const piece = await file.read()

        if (piece !== null) {
          controller.enqueue(piece)

          return
        }

        await file.close()
        controller.close()
      },
      cancel: () => file?.close(),
    },
    { highWaterMark: 0 },
  )
}
