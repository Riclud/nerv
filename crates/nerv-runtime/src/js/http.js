import { op } from "nerv:internal/ops"
import { bodySource, requestFrom } from "nerv:internal/fetch"

// An HTTP server in the shape of Bun's and Deno's: `fetch(request)` gets a standard
// Request and gives back a Response, or a promise of one. Requests are handled at the same
// time, each in its own promise; the server keeps the program alive until it is stopped.

const failure = (error) => {
  console.error(error)

  return new Response("Internal Server Error", { status: 500 })
}

// A body that is all there already goes in one op; a stream goes a piece at a time.
const send = async (reply, response) => {
  const head = [response.status, [...response.headers]]
  const source = bodySource(response)

  if (source === null || typeof source === "string" || source instanceof Uint8Array) {
    await op("http.reply", reply, ...head, source)

    return
  }

  if (response.headers.has("content-length")) {
    await op("http.reply", reply, ...head, await response.bytes())

    return
  }

  const out = await op("http.replyStream", reply, ...head)

  try {
    for await (const piece of response.body) await op("res.write", out, piece)
  } finally {
    await op("res.close", out)
  }
}

export class Server {
  #id
  #hostname
  #port
  #stopped = false
  #finished

  constructor(token, listening, handler, onError) {
    if (token !== CREATE) throw new TypeError("servers are made with serve()")

    this.#id = listening.id
    this.#hostname = listening.hostname
    this.#port = listening.port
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

  async #run(handler, onError) {
    for (;;) {
      const arrived = await op("http.next", this.#id)

      if (arrived.length === 0) return

      for (const raw of arrived) void this.#handle(raw, handler, onError)
    }
  }

  async #handle(raw, handler, onError) {
    const request = requestFrom(raw)

    let response

    try {
      response = await handler(request, this)

      if (!(response instanceof Response)) throw new TypeError("the fetch handler must give a Response")
    } catch (error) {
      response = onError ? await onError(error) : failure(error)
    }

    try {
      await send(raw.reply, response)
    } catch (error) {
      // The client went away while the reply was sent; nobody is left to tell.
      if (error?.code !== "ECONNRESET") console.error(error)
    }
  }

  /** Stops taking requests; the ones being handled still get their replies. */
  async stop() {
    if (this.#stopped) return

    this.#stopped = true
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
 * answers every request with `fetch(request, server)`.
 */
export const serve = async ({ fetch: handler, port = 3000, hostname = "127.0.0.1", onError = undefined, signal = undefined } = {}) => {
  if (typeof handler !== "function") throw new TypeError("serve needs a fetch(request) function")

  const listening = await op("http.listen", String(hostname), Number(port))
  const server = new Server(CREATE, listening, handler, onError)

  signal?.addEventListener("abort", () => void server.stop(), { once: true })

  return server
}

