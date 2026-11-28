import { raceAbort } from "nerv:internal/abortable"
import { decodeForm, encodeMultipart } from "nerv:internal/formdata"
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

const BODY_TYPES = "a string, a Uint8Array, an ArrayBuffer, a Blob, a FormData, URLSearchParams, a ReadableStream or null"

const isBody = (body) => {
  return body === null || typeof body === "string" || body instanceof Uint8Array || body instanceof ReadableStream
}

const FILE_BODY = Symbol.for("nerv.fileBody")

// The bodies that are only another form of bytes become the bytes; a Blob gives its type.
const normalBody = (body, headers) => {
  if (body instanceof FormData) {
    const { bytes, type } = encodeMultipart(body)

    if (!headers.has("content-type")) headers.set("content-type", type)

    return bytes
  }

  if (body instanceof URLSearchParams) {
    if (!headers.has("content-type")) headers.set("content-type", "application/x-www-form-urlencoded;charset=UTF-8")

    return body.toString()
  }

  if (body instanceof Blob) {
    if (body.type && !headers.has("content-type")) headers.set("content-type", body.type)

    return body.bytesNow()
  }

  // A file on disk (or a part of one) is read as it is sent, never all at once.
  if (typeof body?.[FILE_BODY] === "function") {
    if (body.type && !headers.has("content-type")) headers.set("content-type", body.type)

    return body[FILE_BODY]()
  }

  if (body instanceof ArrayBuffer) return new Uint8Array(body)

  if (ArrayBuffer.isView(body) && !(body instanceof Uint8Array)) return new Uint8Array(body.buffer, body.byteOffset, body.byteLength)

  return body
}

let setBody
let rawBody
let splitBody

// What Request and Response share: a body read once, as text, JSON, bytes or a stream.
class Body {
  // A string, a Uint8Array, a ReadableStream, a NetworkBody or null.
  #body
  #stream = null
  #used = false

  constructor(body) {
    if (!isBody(body)) {
      throw new TypeError(`a body must be ${BODY_TYPES}`)
    }

    this.#body = body
  }

  static {
    setBody = (owner, body) => {
      owner.#body = body
    }

    // What the body is made of, without making a stream of it.
    rawBody = (owner) => (owner.#stream ? owner.#stream : owner.#body)

    // The body for a clone: text and bytes are shared; a stream is split in two with tee,
    // one half kept here and the other given to the clone.
    splitBody = (owner) => {
      if (owner.bodyUsed) throw new TypeError("a body already read cannot be cloned")

      const body = owner.#body

      if (body === null || typeof body === "string" || body instanceof Uint8Array) return body

      const [kept, given] = owner.body.tee()

      owner.#body = kept
      owner.#stream = null

      return given
    }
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

  /** The body as a form: multipart/form-data or URL-encoded, by its content type. */
  async formData() {
    const type = this.headers.get("content-type")

    return decodeForm(await this.bytes(), type)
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
      throw new TypeError(`the body of this ${this instanceof Request ? "request" : "response"} was already read`)
    }

    this.#used = true

    return this.#body
  }
}

let fromNetwork
let responseHead

const TEXT = "text/plain;charset=UTF-8"

export class Response extends Body {
  #status
  #statusText
  // Made when first asked for, unless headers were given or the body needs them; until
  // then the type the body implies waits beside.
  #headers
  #type = null

  constructor(body = null, init = undefined) {
    const status = init?.status === undefined ? 200 : init.status
    const statusText = init?.statusText === undefined ? "" : init.statusText
    const given = init?.headers
    const plain = body === null || typeof body === "string" || body instanceof Uint8Array
    const own = (given === undefined || given === null) && plain ? null : new Headers(given)

    super(plain ? body : normalBody(body, own))

    if (!Number.isInteger(status) || status < 200 || status > 599) {
      throw new RangeError(`invalid response status: ${status}`)
    }

    this.#status = status
    this.#statusText = String(statusText)
    this.#headers = own

    if (typeof body !== "string") return

    if (own === null) {
      this.#type = TEXT

      return
    }

    if (!own.has("content-type")) own.set("content-type", TEXT)
  }

  static {
    fromNetwork = (reply, signal) => {
      const response = new Response(null, {
        status: reply.status,
        statusText: reply.statusText,
        headers: reply.headers,
      })

      setBody(response, new NetworkBody(reply.body, signal))

      return response
    }

    // The status and header pairs as they go out, without making Headers nobody asked for.
    responseHead = (response) => {
      if (response.#headers !== null) return [...response.#headers]

      return response.#type === null ? [] : [["content-type", response.#type]]
    }
  }

  /** A response with `value` as JSON, and the content type that says so. */
  clone() {
    const copy = new Response(null, { status: this.#status, statusText: this.#statusText, headers: this.headers })

    setBody(copy, splitBody(this))
    urls.set(copy, this.url)

    return copy
  }

  static json(value, init = {}) {
    if (init?.headers === undefined || init?.headers === null) {
      const response = new Response(JSON.stringify(value), init)

      response.#type = "application/json"

      return response
    }

    const headers = new Headers(init?.headers)

    if (!headers.has("content-type")) headers.set("content-type", "application/json")

    return new Response(JSON.stringify(value), { ...init, headers })
  }

  static redirect(url, status = 302) {
    if (![301, 302, 303, 307, 308].includes(status)) throw new RangeError(`invalid redirect status: ${status}`)

    return new Response(null, { status, headers: { location: String(url) } })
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
    if (this.#headers !== null) return this.#headers

    this.#headers = new Headers()

    if (this.#type !== null) this.#headers.set("content-type", this.#type)

    return this.#headers
  }

  get url() {
    return urls.get(this) ?? ""
  }
}

// The methods the standard writes in capitals whatever the case they were given in.
const NORMALIZED = ["DELETE", "GET", "HEAD", "OPTIONS", "POST", "PUT"]

let incoming
let arrival

// `name\nvalue\n` for every header, as the server packs them, back into pairs.
const unpack = (packed) => {
  const parts = packed.split("\n")
  const pairs = []

  for (let index = 0; index + 1 < parts.length; index += 2) pairs.push([parts[index], parts[index + 1]])

  return pairs
}

// Marks a request made from one that came to the server: its parts are trusted as they are.
const INCOMING = Symbol("incoming")

export class Request extends Body {
  #method
  #url
  #headers = null
  // The headers of a request that came in, packed as the server sends them; made into
  // Headers when first asked for.
  #pairs = null
  #signal
  // For a request that came in: the request as the server gave it, and what starts
  // watching whether its client went away, the first time its signal is asked for.
  #arrival = null
  #watch = null

  constructor(input, init = {}, watch = null) {
    if (input === INCOMING) {
      super(null)

      if (init.body !== null) setBody(this, new NetworkBody(init.body, null))

      this.#method = init.method
      this.#url = init.url
      this.#pairs = init.headers
      this.#signal = null
      this.#arrival = init
      this.#watch = watch

      return
    }

    const from = input instanceof Request ? input : null
    const { method = from?.method ?? "GET", headers = from?.headers, body = null, signal = from?.signal ?? null } = init ?? {}
    const upper = String(method).toUpperCase()
    const verb = NORMALIZED.includes(upper) ? upper : String(method)

    if (body !== null && body !== undefined && (verb === "GET" || verb === "HEAD")) {
      throw new TypeError(`a ${verb} request cannot have a body`)
    }

    const own = new Headers(headers)

    super(normalBody(body ?? null, own))

    this.#method = verb
    this.#url = from ? from.url : new URL(String(input)).href
    this.#headers = own
    this.#signal = signal

    if (typeof body === "string" && !this.#headers.has("content-type")) {
      this.#headers.set("content-type", "text/plain;charset=UTF-8")
    }
  }

  static {
    incoming = (raw, watch) => new Request(INCOMING, raw, watch)
    arrival = (request) => (#arrival in request ? request.#arrival : null)
  }

  get method() {
    return this.#method
  }

  get url() {
    return this.#url
  }

  get headers() {
    this.#headers ??= new Headers(this.#pairs === null ? undefined : unpack(this.#pairs))

    return this.#headers
  }

  // A signal that never aborts when none was given, as the standard has it; for a request
  // that came to the server, one that aborts when its client goes away.
  get signal() {
    this.#signal ??= this.#watch ? this.#watch(this.#arrival) : new AbortController().signal

    return this.#signal
  }

  clone() {
    const copy = new Request(this.#url, { method: this.#method, headers: this.headers, signal: this.#signal })

    setBody(copy, splitBody(this))

    return copy
  }

  get [Symbol.toStringTag]() {
    return "Request"
  }
}

/**
 * A request that came to `nerv:http`'s server, with its body left in the runtime;
 * `watch(raw)` gives its signal when first asked for.
 */
export const requestFrom = (raw, watch) => incoming(raw, watch)

/** The request as the server gave it, for one that came in; null for any other. */
export const arrivalOf = (request) => arrival(request)

/** The header pairs a response goes out with. */
export const headPairs = (response) => responseHead(response)

/** The body of a response as it was given: text, bytes, a stream, or null. */
export const bodySource = (response) => rawBody(response)

// It resolves once the headers are in; the body stays in the runtime until it is read.
// Aborting the signal rejects with its reason and stops the request, or, after the
// response, every read of its body.
// Sends a body that is a stream a piece at a time, while the request is already on its
// way; the response comes back as for any other fetch. A failed or aborted body stops the
// request.
const sendStreamed = async (verb, url, headers, stream, signal) => {
  const { upload, pending } = await op("net.fetchStart", verb, url, headers)
  const finish = cancellableOp("net.fetchFinish", pending)

  let failure = null

  const pumping = (async () => {
    try {
      for await (const piece of stream) await op("res.write", upload, piece instanceof Uint8Array ? piece : new TextEncoder().encode(String(piece)))
    } catch (error) {
      failure = error
      finish.cancel()
      void op("res.close", pending)
    } finally {
      await op("res.close", upload)
    }
  })()

  const sent = finish.promise.catch((cause) => {
    throw new TypeError("fetch failed", { cause })
  })

  const stop = () => {
    finish.cancel()
    void op("res.close", pending)
    void stream.cancel?.().catch(() => {})
  }

  const failed = pumping.then(() => {
    if (failure) throw new TypeError("fetch failed: the request body failed", { cause: failure })

    return new Promise(() => {})
  })

  const reply = await (signal ? raceAbort(Promise.race([sent, failed]), signal, stop) : Promise.race([sent, failed]))

  return reply
}

// It resolves once the headers are in; the body stays in the runtime until it is read.
// Aborting the signal rejects with its reason and stops the request, or, after the
// response, every read of its body.
export const fetch = async (input, init = {}) => {
  const request = input instanceof Request ? input : null
  const {
    method = request?.method ?? "GET",
    headers = request?.headers,
    body = request ? bodyOf(request) : null,
    signal = request?.signal ?? null,
  } = init ?? {}
  const verb = String(method).toUpperCase()
  const requestHeaders = new Headers(headers)
  const payload = normalBody(body, requestHeaders)
  const url = request ? request.url : String(input)

  if (payload !== null && (verb === "GET" || verb === "HEAD")) {
    throw new TypeError(`a ${verb} request cannot have a body`)
  }

  if (payload !== null && typeof payload !== "string" && !(payload instanceof Uint8Array) && !(payload instanceof ReadableStream)) {
    throw new TypeError("a body must be a string, a Uint8Array, a ReadableStream or null")
  }

  if (signal !== null && signal !== undefined && typeof signal.addEventListener !== "function") {
    throw new TypeError("the signal must be an AbortSignal")
  }

  signal?.throwIfAborted()

  if (typeof payload === "string" && !requestHeaders.has("content-type")) {
    requestHeaders.set("content-type", "text/plain;charset=UTF-8")
  }

  const reply = payload instanceof ReadableStream
    ? await sendStreamed(verb, url, [...requestHeaders], payload, signal)
    : await sendWhole(verb, url, [...requestHeaders], payload, signal)

  const response = fromNetwork(reply, signal)

  urls.set(response, reply.url)

  return response
}

const sendWhole = (verb, url, headers, payload, signal) => {
  const { promise, cancel } = cancellableOp("net.fetch", verb, url, headers, payload)

  const sent = promise.catch((cause) => {
    throw new TypeError("fetch failed", { cause })
  })

  return signal ? raceAbort(sent, signal, cancel) : sent
}

// A request's body as it goes on: text and bytes whole, anything that streams as a stream,
// so a request that came to a server can be passed on without being read first.
const bodyOf = (request) => {
  const source = rawBody(request)

  if (source === null || typeof source === "string" || source instanceof Uint8Array) return source

  return request.body
}
