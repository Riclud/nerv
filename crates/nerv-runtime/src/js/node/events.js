import { inspect } from "nerv:internal/inspect"

// Node's EventEmitter, with its order and its quirks: listeners run in the order they were
// added, an `error` nobody listens to is thrown, and `newListener` comes before the add.

const invalid = (name, value) => {
  return Object.assign(new TypeError(`The "${name}" argument must be of type function. Received ${typeof value}`), {
    code: "ERR_INVALID_ARG_TYPE",
  })
}

export const errorMonitor = Symbol("events.errorMonitor")

let defaultMaxListeners = 10

export class EventEmitter {
  #events = new Map()
  #maxListeners = undefined

  static get defaultMaxListeners() {
    return defaultMaxListeners
  }

  static set defaultMaxListeners(value) {
    defaultMaxListeners = value
  }

  static errorMonitor = errorMonitor

  setMaxListeners(count) {
    this.#maxListeners = count

    return this
  }

  getMaxListeners() {
    return this.#maxListeners ?? defaultMaxListeners
  }

  #add(name, listener, prepend, once) {
    if (typeof listener !== "function") throw invalid("listener", listener)

    if (this.#events.has("newListener")) this.emit("newListener", name, listener)

    const entry = { listener, once }
    const list = this.#events.get(name) ?? []

    if (prepend) {
      list.unshift(entry)
    } else {
      list.push(entry)
    }

    this.#events.set(name, list)

    return this
  }

  on(name, listener) {
    return this.#add(name, listener, false, false)
  }

  addListener(name, listener) {
    return this.on(name, listener)
  }

  prependListener(name, listener) {
    return this.#add(name, listener, true, false)
  }

  once(name, listener) {
    return this.#add(name, listener, false, true)
  }

  prependOnceListener(name, listener) {
    return this.#add(name, listener, true, true)
  }

  off(name, listener) {
    const list = this.#events.get(name)

    if (!list) return this

    // The last one added goes first, as in Node.
    const index = list.findLastIndex((entry) => entry.listener === listener)

    if (index === -1) return this

    list.splice(index, 1)

    if (list.length === 0) this.#events.delete(name)

    if (this.#events.has("removeListener")) this.emit("removeListener", name, listener)

    return this
  }

  removeListener(name, listener) {
    return this.off(name, listener)
  }

  removeAllListeners(name = undefined) {
    const names = name === undefined ? [...this.#events.keys()] : [name]

    for (const each of names) {
      for (const { listener } of [...(this.#events.get(each) ?? [])].reverse()) this.off(each, listener)
    }

    return this
  }

  emit(name, ...args) {
    if (name === "error" && this.#events.has(errorMonitor)) this.emit(errorMonitor, ...args)

    const list = this.#events.get(name)

    if (!list || list.length === 0) {
      if (name !== "error") return false

      const [error] = args

      if (error instanceof Error) throw error

      throw Object.assign(new Error(`Unhandled error. (${inspect(error)})`), { code: "ERR_UNHANDLED_ERROR", context: error })
    }

    // A listener added or removed while emitting does not change this round.
    for (const entry of [...list]) {
      if (entry.once) this.off(name, entry.listener)

      entry.listener.apply(this, args)
    }

    return true
  }

  listeners(name) {
    return (this.#events.get(name) ?? []).map((entry) => entry.listener)
  }

  rawListeners(name) {
    return this.listeners(name)
  }

  listenerCount(name, listener = undefined) {
    const list = this.#events.get(name) ?? []

    return listener === undefined ? list.length : list.filter((entry) => entry.listener === listener).length
  }

  eventNames() {
    return [...this.#events.keys()]
  }
}

/** The arguments of the next `name` event, or a rejection on an `error` before it. */
export const once = (emitter, name, { signal = undefined } = {}) => {
  return new Promise((resolve, reject) => {
    signal?.throwIfAborted()

    const done = (...args) => {
      emitter.off("error", failed)
      resolve(args)
    }

    const failed = (error) => {
      emitter.off(name, done)
      reject(error)
    }

    emitter.once(name, done)

    if (name !== "error") emitter.once("error", failed)

    signal?.addEventListener("abort", () => {
      emitter.off(name, done)
      emitter.off("error", failed)
      reject(signal.reason)
    }, { once: true })
  })
}

EventEmitter.EventEmitter = EventEmitter
EventEmitter.once = once

export default EventEmitter
