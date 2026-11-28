import { cancellableOp } from "nerv:internal/ops"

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

export class Response {
  // A string, a Uint8Array or null.
  #body
  #used = false
  #status
  #statusText
  #headers

  constructor(body = null, init = {}) {
    const { status = 200, statusText = "", headers = undefined } = init ?? {}

    if (!Number.isInteger(status) || status < 200 || status > 599) {
      throw new RangeError(`invalid response status: ${status}`)
    }

    if (body !== null && typeof body !== "string" && !(body instanceof Uint8Array)) {
      throw new TypeError("a body must be a string, a Uint8Array or null")
    }

    this.#body = body
    this.#status = status
    this.#statusText = String(statusText)
    this.#headers = new Headers(headers)

    if (typeof body === "string" && !this.#headers.has("content-type")) {
      this.#headers.set("content-type", "text/plain;charset=UTF-8")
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

  get bodyUsed() {
    return this.#used
  }

  async text() {
    const body = this.#consume()

    if (body === null) return ""

    if (typeof body === "string") return body

    return new TextDecoder().decode(body)
  }

  async json() {
    return JSON.parse(await this.text())
  }

  async bytes() {
    const body = this.#consume()

    if (body === null) return new Uint8Array(0)

    if (typeof body === "string") return new TextEncoder().encode(body)

    return body
  }

  async arrayBuffer() {
    const bytes = await this.bytes()

    return bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength)
  }

  // A body can be read once, like in the standard; the second read is a TypeError.
  #consume() {
    if (this.#used) {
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

// The whole body is buffered by the runtime before it gets here; streaming comes later.
// Aborting the signal rejects with its reason and stops the request; once the response has
// resolved there is nothing left to stop.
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

  const response = new Response(reply.body, {
    status: reply.status,
    statusText: reply.statusText,
    headers: reply.headers,
  })

  urls.set(response, reply.url)

  return response
}
