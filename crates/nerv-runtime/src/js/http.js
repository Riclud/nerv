import { cancellableOp, op, opSync } from "nerv:internal/ops"
import { arrivalOf, bodySource, headPairs, requestFrom } from "nerv:internal/fetch"

// An HTTP server in the shape of Bun's and Deno's: `fetch(request)` gets a standard
// Request and gives back a Response, or a promise of one. Requests are handled at the same
// time, each in its own promise; the server keeps the program alive until it is stopped.

const failure = (error) => {
  console.error(error)

  return new Response("Internal Server Error", { status: 500 })
}

// A body that is all there already goes out at once, in a sync op: handing a reply to
// the server never waits. A stream goes a piece at a time, and gives the promise of that.
// The reply ops also let go of the request's watch on its client, so that costs no op.
const send = (raw, response) => {
  const { status } = response
  const pairs = headPairs(response)
  const source = bodySource(response)

  if (source === null || typeof source === "string" || source instanceof Uint8Array) {
    opSync("http.reply", raw.reply, status, pairs, source, raw.gone)

    return null
  }

  return sendStream(raw, response, status, pairs)
}

const sendStream = async (raw, response, status, pairs) => {
  if (response.headers.has("content-length")) {
    opSync("http.reply", raw.reply, status, pairs, await response.bytes(), raw.gone)

    return
  }

  const out = opSync("http.replyStream", raw.reply, status, pairs, raw.gone)

  try {
    for await (const piece of response.body) await op("res.write", out, piece)
  } finally {
    await op("res.close", out)
  }
}

// Only when the handler asks for request.signal: an op a request is not free.
const watch = (raw) => {
  const controller = new AbortController()

  raw.watching = cancellableOp("http.gone", raw.gone)
  raw.watching.promise.then((gone) => {
    if (gone) controller.abort(new DOMException("The client went away", "AbortError"))
  }, () => {})

  return controller.signal
}

// Bun's default limit on a request body.
const MAX_BODY = 128 * 1024 * 1024

export class Server {
  #bound
  #id = null
  #serving
  #hostname
  #port
  #stopped = false
  #finished

  constructor(token, bound, handler, onError, maxBody) {
    if (token !== CREATE) throw new TypeError("servers are made with serve()")

    this.#bound = bound.id
    this.#hostname = bound.hostname
    this.#port = bound.port
    this.#serving = op("http.serve", bound.id, maxBody).then((id) => {
      this.#id = id
    })
    this.#finished = this.#run(handler, onError)
  }

  get hostname() {
    return this.#hostname
  }

  get port() {
    return this.#port
  }

  get url() {
    return new URL(`http://${this.#hostname.includes(":") ? `[${this.#hostname}]` : this.#hostname}:${this.#port}/`)
  }

  /** Resolves once the server has stopped. */
  get finished() {
    return this.#finished
  }

  /** Where the request came from: `{ address, port, family }`. */
  requestIP(request) {
    const raw = arrivalOf(request)

    if (raw === null) return null

    return { address: raw.address, port: raw.peerPort, family: raw.family }
  }

  async #run(handler, onError) {
    await this.#serving

    while (!this.#stopped) {
      let arrived

      try {
        arrived = await op("http.next", this.#id)
      } catch (error) {
        // stop() closed the listener between two batches; that is the end, not a failure.
        if (this.#stopped && error?.code === "EBADF") return

        throw error
      }

      if (arrived.length === 0) return

      for (const raw of arrived) void this.#handle(raw, handler, onError)
    }
  }

  async #handle(raw, handler, onError) {
    const request = requestFrom(raw, watch)

    let response

    try {
      response = handler(request, this)

      // One given at once is not awaited: a turn of the loop a request is not free.
      if (!(response instanceof Response)) response = await response

      if (!(response instanceof Response)) throw new TypeError("the fetch handler must give a Response")
    } catch (error) {
      response = onError ? await onError(error) : failure(error)
    }

    try {
      const sending = send(raw, response)

      if (sending !== null) await sending
    } catch (error) {
      // The client went away while the reply was sent; nobody is left to tell.
      if (error?.code !== "ECONNRESET") console.error(error)
    } finally {
      raw.watching?.cancel()
    }
  }

  /** Stops taking requests; the ones being handled still get their replies. */
  async stop() {
    if (this.#stopped) return

    this.#stopped = true
    await this.#serving
    await op("res.close", this.#id)
    await this.#finished
  }

  async [Symbol.asyncDispose]() {
    await this.stop()
  }
}

const CREATE = Symbol("create")

/**
 * Listens on `hostname` (127.0.0.1 unless told) and `port` (0 for any free one) and
 * answers every request with `fetch(request, server)`. The port is taken at once, so
 * `server.port` is known as soon as it returns; a body over `maxRequestBodySize` (128 MiB
 * unless told) gets a 413.
 */
export const serve = (options = {}) => {
  const { fetch: handler, port = 3000, hostname = "127.0.0.1", onError = undefined, signal = undefined, maxRequestBodySize = MAX_BODY } = options

  if (typeof handler !== "function") throw new TypeError("serve needs a fetch(request) function")

  const bound = opSync("http.bind", String(hostname), Number(port))
  const server = new Server(CREATE, bound, handler, onError, Number(maxRequestBodySize))

  signal?.addEventListener("abort", () => void server.stop(), { once: true })

  return server
}
