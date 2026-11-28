// Blob and File: bytes held in memory, with a type. They go into Response and Request
// bodies and into what writes take.

const encoder = new TextEncoder()

const bytesOfPart = (part) => {
  if (part instanceof Blob) return part.bytesNow()

  if (typeof part === "string") return encoder.encode(part)

  if (part instanceof ArrayBuffer) return new Uint8Array(part)

  if (ArrayBuffer.isView(part)) return new Uint8Array(part.buffer, part.byteOffset, part.byteLength)

  return encoder.encode(String(part))
}

const join = (parts) => {
  const pieces = parts.map(bytesOfPart)

  if (pieces.length === 1) return pieces[0].slice()

  const bytes = new Uint8Array(pieces.reduce((sum, piece) => sum + piece.length, 0))

  let offset = 0

  for (const piece of pieces) {
    bytes.set(piece, offset)
    offset += piece.length
  }

  return bytes
}

export class Blob {
  #bytes
  #type

  constructor(parts = [], options = {}) {
    if (typeof parts?.[Symbol.iterator] !== "function") {
      throw new TypeError("a Blob is made from a sequence of parts")
    }

    this.#bytes = join([...parts])
    this.#type = String(options?.type ?? "").toLowerCase()
  }

  get size() {
    return this.#bytes.length
  }

  get type() {
    return this.#type
  }

  /** The bytes themselves, for nerv's own modules; not a copy. */
  bytesNow() {
    return this.#bytes
  }

  async bytes() {
    return this.#bytes.slice()
  }

  async arrayBuffer() {
    return this.#bytes.slice().buffer
  }

  async text() {
    return new TextDecoder().decode(this.#bytes)
  }

  slice(start = 0, end = this.size, type = "") {
    return new Blob([this.#bytes.slice(start, end)], { type })
  }

  stream() {
    const bytes = this.#bytes

    return new ReadableStream({
      start(controller) {
        if (bytes.length > 0) controller.enqueue(bytes.slice())

        controller.close()
      },
    })
  }

  get [Symbol.toStringTag]() {
    return "Blob"
  }
}

export class File extends Blob {
  #name
  #lastModified

  constructor(parts, name, options = {}) {
    super(parts, options)
    this.#name = String(name)
    this.#lastModified = options?.lastModified ?? Date.now()
  }

  get name() {
    return this.#name
  }

  get lastModified() {
    return this.#lastModified
  }

  get [Symbol.toStringTag]() {
    return "File"
  }
}
