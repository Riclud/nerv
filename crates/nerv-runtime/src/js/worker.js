import { cancellableOp, op, opSync } from "nerv:internal/ops"

// Web Workers: the script runs on a thread of its own with its own engine, and the two sides
// talk only by messages, copied across (plain objects, arrays, strings, numbers, booleans,
// null and Uint8Arrays). The worker keeps the program alive until it ends, `terminate()` is
// called, or `unref()` lets the program end without it.

const pathOf = (url) => {
  const text = url instanceof URL ? url.href : String(url)

  if (text.startsWith("file:")) return decodeURIComponent(new URL(text).pathname)

  if (text.startsWith("/")) return text

  return `${opSync("process.cwd")}/${text}`
}

// An `onmessage` or `onerror` property, as event handler attributes are.
const handlerProperty = (type, Kind) => {
  Object.defineProperty(Kind.prototype, `on${type}`, {
    get() {
      return this.handlers?.[type] ?? null
    },
    set(handler) {
      const handlers = (this.handlers ??= {})

      if (handlers[type]) this.removeEventListener(type, handlers[type])

      handlers[type] = typeof handler === "function" ? handler : null

      if (handlers[type]) this.addEventListener(type, handlers[type])
    },
    configurable: true,
  })
}

export class Worker extends EventTarget {
  #started
  #to = null
  #from = null
  #posted = Promise.resolve()
  #listening = null
  #ended = false

  constructor(url, _options = {}) {
    super()

    this.#started = op("worker.start", pathOf(url)).then(({ to, from }) => {
      this.#to = to
      this.#from = from
      void this.#listen()
    })
  }

  async #listen() {
    while (!this.#ended) {
      const { promise, cancel } = cancellableOp("worker.next", this.#from)

      this.#listening = cancel

      const arrived = await promise

      this.#listening = null

      if (arrived === null) {
        this.#end()

        return
      }

      if ("error" in arrived) {
        this.dispatchEvent(new ErrorEvent("error", { message: arrived.error }))

        continue
      }

      this.dispatchEvent(new MessageEvent("message", { data: arrived.data }))
    }
  }

  #end(terminate = false) {
    if (this.#ended) return

    this.#ended = true
    this.#listening?.()
    void this.#started.then(() => {
      return Promise.all([op(terminate ? "worker.terminate" : "res.close", this.#to), op("res.close", this.#from)])
    })
  }

  /** Sends a copy of `data` to the worker; messages arrive in the order they were sent. */
  postMessage(data) {
    this.#posted = Promise.all([this.#started, this.#posted]).then(() => {
      if (!this.#ended) return op("worker.post", this.#to, data)
    })
  }

  /** Stops the worker where it is, even in the middle of a long computation. */
  terminate() {
    this.#end(true)
  }

  /** Lets the program end while the worker is still there. */
  unref() {
    this.#ended = true
    this.#listening?.()
  }
}

handlerProperty("message", Worker)
handlerProperty("error", Worker)
