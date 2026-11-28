import { cancellableOp, op } from "nerv:internal/ops"
import { isDisturbed, readAllBytes, ReadableStream } from "nerv:internal/streams"

const TOKEN = /^[!#$%&'*+\-.^_`|~0-9A-Za-z]+$/

const normalizeName = (name) => {
  const text = String(name)

  if (!TOKEN.test(text)) {
    throw new TypeError(`invalid header name: ${text}`)
  }

  return text.toLowerCase()
}

export class Headers {
  // Lowercase name -> the values added under it, in order.
  #map = new Map()

  constructor(init = undefined) {
    if (init === undefined || init === null) return

    if (typeof init !== "object") {
      throw new TypeError("headers must be an object, a Headers or a list of pairs")
    }

    if (typeof init[Symbol.iterator] === "function") {
      for (const pair of init) {
        const entry = [...pair]

        if (entry.length !== 2) {
          throw new TypeError("every header must be a [name, value] pair")
        }

        this.append(entry[0], entry[1])
      }

      return
    }

    for (const [name, value] of Object.entries(init)) {
      this.append(name, value)
    }
  }

  append(name, value) {
    const key = normalizeName(name)
    const values = this.#map.get(key) ?? []

    values.push(String(value).trim())
    this.#map.set(key, values)
  }

  set(name, value) {
    this.#map.set(normalizeName(name), [String(value).trim()])
  }

  get(name) {
    const values = this.#map.get(normalizeName(name))

    return values === undefined ? null : values.join(", ")
  }

  has(name) {
    return this.#map.has(normalizeName(name))
  }

  delete(name) {
    this.#map.delete(normalizeName(name))
  }

  forEach(callback, thisArg = undefined) {
    for (const [name, value] of this) {
      callback.call(thisArg, value, name, this)
    }
  }

  *keys() {
    for (const [name] of this) yield name
  }

  *values() {
    for (const [, value] of this) yield value
  }

  *entries() {
    for (const name of [...this.#map.keys()].sort()) {
      yield [name, this.#map.get(name).join(", ")]
    }
  }

  [Symbol.iterator]() {
    return this.entries()
  }
}

// The final URL of a response that came over the network; a built Response has none.
const urls = new WeakMap()

const CHUNK = 64 * 1024

// A body nobody read to the end is closed once it is collected, which lets the connection
// go. The response and its stream both hold the body, so it outlives whichever goes first.
const unread = new FinalizationRegistry((id) => void op("res.close", id))

// The body of a response from the network, left in the runtime until it is read. Reads
// stop with the reason when the request's signal aborts.
class NetworkBody {
  #id
  #signal
  #closed = false

  constructor(id, signal) {
    this.#id = id
    this.#signal = signal
    unread.register(this, id, this)
  }

  read() {
    return this.#run("res.read", CHUNK)
  }

  async readAll() {
    const bytes = await this.#run("res.readAll")

    this.close()

    return bytes
  }

  close() {
    if (this.#closed) return

    this.#closed = true
    unread.unregister(this)
    void op("res.close", this.#id)
  }

  #run(name, ...args) {
    const { promise, cancel } = cancellableOp(name, this.#id, ...args)

    const read = promise.catch((cause) => {
      throw new TypeError("the body could not be read", { cause })
    })

    if (!this.#signal) return read

    return raceAbort(read, this.#signal, () => {
      cancel()
      this.close()
    })
  }

  stream() {
    return new ReadableStream(
      {
        pull: async (controller) => {
          const piece = await this.read()

          if (piece !== null) {
            controller.enqueue(piece)

            return
          }

          this.close()
          controller.close()
        },
        cancel: () => this.close(),
      },
      { highWaterMark: 0 },
    )
  }
}

const BODY_TYPES = "a string, a Uint8Array, a ReadableStream or null"

const isBody = (body) => {
  return body === null || typeof body === "string" || body instanceof Uint8Array || body instanceof ReadableStream
}

let fromNetwork

export class Response {
  // A string, a Uint8Array, a ReadableStream, a NetworkBody or null.
  #body
  #stream = null
  #used = false
  #status
  #statusText
  #headers

  constructor(body = null, init = {}) {
    const { status = 200, statusText = "", headers = undefined } = init ?? {}

    if (!Number.isInteger(status) || status < 200 || status > 599) {
      throw new RangeError(`invalid response status: ${status}`)
    }

    if (!isBody(body)) {
      throw new TypeError(`a body must be ${BODY_TYPES}`)
    }

    this.#body = body
    this.#status = status
    this.#statusText = String(statusText)
    this.#headers = new Headers(headers)

    if (typeof body === "string" && !this.#headers.has("content-type")) {
      this.#headers.set("content-type", "text/plain;charset=UTF-8")
    }
  }

  static {
    fromNetwork = (reply, signal) => {
      const response = new Response(null, {
        status: reply.status,
        statusText: reply.statusText,
        headers: reply.headers,
      })

      response.#body = new NetworkBody(reply.body, signal)

      return response
    }
  }

  get status() {
    return this.#status
  }

  get statusText() {
    return this.#statusText
  }

  get ok() {
    return this.#status >= 200 && this.#status <= 299
  }

  get headers() {
    return this.#headers
  }

  get url() {
    return urls.get(this) ?? ""
  }

  /** The body as a stream of Uint8Arrays, or null when there is none. */
  get body() {
    const body = this.#body

    if (body === null) return null

    if (body instanceof ReadableStream) return body

    if (this.#stream) return this.#stream

    if (body instanceof NetworkBody) {
      this.#stream = body.stream()

      return this.#stream
    }

    const bytes = typeof body === "string" ? new TextEncoder().encode(body) : body

    this.#stream = new ReadableStream({
      start(controller) {
        controller.enqueue(bytes)
        controller.close()
      },
    })

    return this.#stream
  }

  get bodyUsed() {
    const stream = this.#streamMade()

    return this.#used || (stream !== null && isDisturbed(stream))
  }

  #streamMade() {
    return this.#body instanceof ReadableStream ? this.#body : this.#stream
  }

  async text() {
    const body = this.#consume()

    if (typeof body === "string") return body

    return new TextDecoder().decode(await this.#bytesOf(body))
  }

  async json() {
    return JSON.parse(await this.text())
  }

  async bytes() {
    const body = this.#consume()

    if (typeof body === "string") return new TextEncoder().encode(body)

    return this.#bytesOf(body)
  }

  async arrayBuffer() {
    const bytes = await this.bytes()

    if (bytes.byteOffset === 0 && bytes.byteLength === bytes.buffer.byteLength) return bytes.buffer

    return bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength)
  }

  // A network body nobody streamed comes over in one op, which hands the bytes over whole.
  #bytesOf(body) {
    if (body === null) return new Uint8Array(0)

    if (body instanceof Uint8Array) return body

    if (body instanceof NetworkBody && !this.#stream) return body.readAll()

    return readAllBytes(this.body)
  }

  // A body can be read once, like in the standard; the second read is a TypeError.
  #consume() {
    if (this.bodyUsed || this.#streamMade()?.locked) {
      throw new TypeError("the body of this response was already read")
    }

    this.#used = true

    return this.#body
  }
}

// Waits for `promise`, but settles with the signal's reason as soon as the signal aborts,
// and then tells the runtime to drop the work behind it.
const raceAbort = (promise, signal, cancel) => {
  return new Promise((resolve, reject) => {
    if (signal.aborted) {
      cancel()
      reject(signal.reason)

      return
    }

    const onabort = () => {
      cancel()
      reject(signal.reason)
    }

    const settle = (settler) => (value) => {
      signal.removeEventListener("abort", onabort)
      settler(value)
    }

    signal.addEventListener("abort", onabort, { once: true })
    promise.then(settle(resolve), settle(reject))
  })
}

// It resolves once the headers are in; the body stays in the runtime until it is read.
// Aborting the signal rejects with its reason and stops the request, or, after the
// response, every read of its body.
export const fetch = async (input, init = {}) => {
  const { method = "GET", headers = undefined, body = null, signal = null } = init ?? {}
  const verb = String(method).toUpperCase()
  const requestHeaders = new Headers(headers)

  if (body !== null && (verb === "GET" || verb === "HEAD")) {
    throw new TypeError(`a ${verb} request cannot have a body`)
  }

  if (body !== null && typeof body !== "string" && !(body instanceof Uint8Array)) {
    throw new TypeError("a body must be a string, a Uint8Array or null")
  }

  if (signal !== null && signal !== undefined && typeof signal.addEventListener !== "function") {
    throw new TypeError("the signal must be an AbortSignal")
  }

  signal?.throwIfAborted()

  const { promise, cancel } = cancellableOp(
    "net.fetch",
    verb,
    String(input),
    [...requestHeaders],
    body,
  )

  const request = promise.catch((cause) => {
    throw new TypeError("fetch failed", { cause })
  })

  const reply = await (signal ? raceAbort(request, signal, cancel) : request)

  const response = fromNetwork(reply, signal)

  urls.set(response, reply.url)

  return response
}
