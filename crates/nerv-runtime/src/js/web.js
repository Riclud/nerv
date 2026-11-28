import { inspect } from "nerv:internal/inspect"
import { opSync } from "nerv:internal/ops"
import { unrefTimer } from "nerv:internal/timers"

const custom = Symbol.for("nodejs.util.inspect.custom")

const tag = (type, name) => {
  Object.defineProperty(type.prototype, Symbol.toStringTag, { value: name, configurable: true })
}

// Node's errors carry a `code` next to the name; code written for Node checks it.
const nodeError = (Type, code, message) => {
  return Object.assign(new Type(message), { code })
}

const describe = (value) => {
  if (typeof value === "string") return `type string ('${value}')`

  if (value === null || value === undefined) return String(value)

  return typeof value === "object" || typeof value === "function"
    ? `an instance of ${value.constructor?.name ?? "Object"}`
    : `type ${typeof value} (${String(value)})`
}

// The legacy numeric codes of the DOMException names that have one.
const CODES = {
  IndexSizeError: [1, "INDEX_SIZE_ERR"],
  HierarchyRequestError: [3, "HIERARCHY_REQUEST_ERR"],
  WrongDocumentError: [4, "WRONG_DOCUMENT_ERR"],
  InvalidCharacterError: [5, "INVALID_CHARACTER_ERR"],
  NoModificationAllowedError: [7, "NO_MODIFICATION_ALLOWED_ERR"],
  NotFoundError: [8, "NOT_FOUND_ERR"],
  NotSupportedError: [9, "NOT_SUPPORTED_ERR"],
  InUseAttributeError: [10, "INUSE_ATTRIBUTE_ERR"],
  InvalidStateError: [11, "INVALID_STATE_ERR"],
  SyntaxError: [12, "SYNTAX_ERR"],
  InvalidModificationError: [13, "INVALID_MODIFICATION_ERR"],
  NamespaceError: [14, "NAMESPACE_ERR"],
  InvalidAccessError: [15, "INVALID_ACCESS_ERR"],
  TypeMismatchError: [17, "TYPE_MISMATCH_ERR"],
  SecurityError: [18, "SECURITY_ERR"],
  NetworkError: [19, "NETWORK_ERR"],
  AbortError: [20, "ABORT_ERR"],
  URLMismatchError: [21, "URL_MISMATCH_ERR"],
  QuotaExceededError: [22, "QUOTA_EXCEEDED_ERR"],
  TimeoutError: [23, "TIMEOUT_ERR"],
  InvalidNodeTypeError: [24, "INVALID_NODE_TYPE_ERR"],
  DataCloneError: [25, "DATA_CLONE_ERR"],
}

export class DOMException extends Error {
  #name

  constructor(message = "", options = "Error") {
    const { name = "Error", cause } = typeof options === "object" && options !== null
      ? options
      : { name: options }

    super(String(message), cause === undefined ? undefined : { cause })
    this.#name = String(name)
  }

  get name() {
    return this.#name
  }

  get code() {
    return CODES[this.#name]?.[0] ?? 0
  }
}

tag(DOMException, "DOMException")

for (const [code, constant] of Object.values(CODES)) {
  const property = { value: code, enumerable: true }

  Object.defineProperty(DOMException, constant, property)
  Object.defineProperty(DOMException.prototype, constant, property)
}

let begin
let end
let stopped
let trust

export class Event {
  #type
  #bubbles
  #cancelable
  #composed
  #timeStamp = opSync("time.now")
  #target = null
  #currentTarget = null
  #prevented = false
  #stopped = false
  #trusted = false

  static NONE = 0
  static CAPTURING_PHASE = 1
  static AT_TARGET = 2
  static BUBBLING_PHASE = 3

  constructor(type, init = {}) {
    if (arguments.length === 0) {
      throw nodeError(TypeError, "ERR_MISSING_ARGS", 'The "type" argument must be specified')
    }

    const { bubbles = false, cancelable = false, composed = false } = init ?? {}

    this.#type = String(type)
    this.#bubbles = Boolean(bubbles)
    this.#cancelable = Boolean(cancelable)
    this.#composed = Boolean(composed)
  }

  static {
    begin = (event, target) => {
      event.#target = target
      event.#currentTarget = target
    }

    end = (event) => {
      event.#currentTarget = null
    }

    stopped = (event) => event.#stopped

    trust = (event) => {
      event.#trusted = true

      return event
    }
  }

  get type() {
    return this.#type
  }

  get target() {
    return this.#target
  }

  get srcElement() {
    return this.#target
  }

  get currentTarget() {
    return this.#currentTarget
  }

  get bubbles() {
    return this.#bubbles
  }

  get cancelable() {
    return this.#cancelable
  }

  get composed() {
    return this.#composed
  }

  get defaultPrevented() {
    return this.#cancelable && this.#prevented
  }

  get isTrusted() {
    return this.#trusted
  }

  get timeStamp() {
    return this.#timeStamp
  }

  get eventPhase() {
    return this.#currentTarget === null ? Event.NONE : Event.AT_TARGET
  }

  composedPath() {
    return this.#currentTarget === null ? [] : [this.#currentTarget]
  }

  preventDefault() {
    this.#prevented = true
  }

  // There is no tree to bubble through, so stopping propagation and stopping the other
  // listeners of the same target are the same thing.
  stopPropagation() {
    this.#stopped = true
  }

  stopImmediatePropagation() {
    this.#stopped = true
  }

  [custom]() {
    return `${this.constructor.name} ${inspect({
      type: this.#type,
      defaultPrevented: this.defaultPrevented,
      cancelable: this.#cancelable,
      timeStamp: this.#timeStamp,
    })}`
  }
}

tag(Event, "Event")

export class CustomEvent extends Event {
  #detail

  constructor(type, init = {}) {
    super(type, init)
    this.#detail = init?.detail ?? null
  }

  get detail() {
    return this.#detail
  }
}

tag(CustomEvent, "CustomEvent")

/** What a worker and its parent send each other. */
export class MessageEvent extends Event {
  #data

  constructor(type, init = {}) {
    super(type, init)
    this.#data = init?.data ?? null
  }

  get data() {
    return this.#data
  }
}

tag(MessageEvent, "MessageEvent")

/** An error in a worker, as its parent hears of it. */
export class ErrorEvent extends Event {
  #message
  #error

  constructor(type, init = {}) {
    super(type, init)
    this.#message = String(init?.message ?? "")
    this.#error = init?.error
  }

  get message() {
    return this.#message
  }

  get error() {
    return this.#error
  }
}

tag(ErrorEvent, "ErrorEvent")

// A listener that throws must not stop the others, and nobody awaits a dispatch, so the
// error leaves through a timer and reaches the uncaught handler, as in Node.
const report = (error) => {
  setTimeout(() => {
    throw error
  }, 0)
}

export class EventTarget {
  // Type -> the listeners in the order they were added.
  #listeners = new Map()

  addEventListener(type, listener, options = undefined) {
    if (listener === null || listener === undefined) return

    const { once = false, signal = undefined } = typeof options === "object" && options !== null
      ? options
      : {}

    if (signal?.aborted) return

    const entries = this.#listeners.get(String(type)) ?? []

    if (entries.some((entry) => entry.listener === listener)) return

    entries.push({ listener, once: Boolean(once), removed: false })
    this.#listeners.set(String(type), entries)

    signal?.addEventListener("abort", () => this.removeEventListener(type, listener), {
      once: true,
    })
  }

  removeEventListener(type, listener) {
    const entries = this.#listeners.get(String(type))
    const at = entries?.findIndex((entry) => entry.listener === listener) ?? -1

    if (at === -1) return

    entries[at].removed = true
    entries.splice(at, 1)
  }

  dispatchEvent(event) {
    if (!(event instanceof Event)) {
      throw nodeError(
        TypeError,
        "ERR_INVALID_ARG_TYPE",
        `The "event" argument must be an instance of Event. Received ${describe(event)}`,
      )
    }

    if (event.currentTarget !== null) {
      throw new DOMException("The event is already being dispatched", "InvalidStateError")
    }

    begin(event, this)

    // A listener added during the dispatch waits for the next one.
    for (const entry of [...(this.#listeners.get(event.type) ?? [])]) {
      if (entry.removed) continue

      if (entry.once) this.removeEventListener(event.type, entry.listener)

      try {
        const { listener } = entry

        if (typeof listener === "function") listener.call(this, event)
        else listener.handleEvent?.(event)
      } catch (error) {
        report(error)
      }

      if (stopped(event)) break
    }

    end(event)

    return !event.defaultPrevented
  }
}

tag(EventTarget, "EventTarget")

const CREATE = Symbol("create")

let abortSignal
let newSignal

// Takes the listeners of a combined signal off its sources, once it aborted or was collected.
const forget = (listeners) => {
  for (const [source, listener] of listeners) source.deref()?.removeEventListener("abort", listener)
}

const collected = new FinalizationRegistry(forget)

export class AbortSignal extends EventTarget {
  #aborted = false
  #reason = undefined
  #handler = null
  #listening = false

  constructor(token) {
    if (token !== CREATE) {
      throw nodeError(TypeError, "ERR_ILLEGAL_CONSTRUCTOR", "Illegal constructor")
    }

    super()
  }

  static {
    newSignal = () => new AbortSignal(CREATE)

    abortSignal = (signal, reason) => {
      if (signal.#aborted) return

      signal.#aborted = true
      signal.#reason = reason === undefined
        ? new DOMException("This operation was aborted", "AbortError")
        : reason
      signal.dispatchEvent(trust(new Event("abort")))
    }
  }

  get aborted() {
    return this.#aborted
  }

  get reason() {
    return this.#reason
  }

  get onabort() {
    return this.#handler
  }

  // The handler counts as a listener added the first time one is set.
  set onabort(handler) {
    this.#handler = typeof handler === "function" ? handler : null

    if (this.#listening || this.#handler === null) return

    this.#listening = true
    this.addEventListener("abort", (event) => this.#handler?.call(this, event))
  }

  throwIfAborted() {
    if (this.#aborted) throw this.#reason
  }

  static abort(reason = undefined) {
    const signal = newSignal()

    abortSignal(signal, reason)

    return signal
  }

  // The timer does not keep the program alive, as in Node: a timeout alone is not work.
  static timeout(delay) {
    if (typeof delay !== "number") {
      throw nodeError(
        TypeError,
        "ERR_INVALID_ARG_TYPE",
        `The "delay" argument must be of type number. Received ${describe(delay)}`,
      )
    }

    if (!Number.isInteger(delay) || delay < 0 || delay > 4294967295) {
      const rule = Number.isInteger(delay) ? ">= 0 && <= 4294967295" : "an integer"

      throw nodeError(
        RangeError,
        "ERR_OUT_OF_RANGE",
        `The value of "delay" is out of range. It must be ${rule}. Received ${delay}`,
      )
    }

    const signal = newSignal()
    const reason = () => new DOMException("The operation was aborted due to timeout", "TimeoutError")

    unrefTimer(setTimeout(() => abortSignal(signal, reason()), delay))

    return signal
  }

  static any(signals) {
    if (signals === null || typeof signals?.[Symbol.iterator] !== "function") {
      throw nodeError(TypeError, "ERR_INVALID_ARG_TYPE", "signals cannot be converted to sequence.")
    }

    const sources = [...signals]

    for (const [index, source] of sources.entries()) {
      if (!(source instanceof AbortSignal)) {
        throw nodeError(
          TypeError,
          "ERR_INVALID_ARG_TYPE",
          `signals[${index}] is not of type AbortSignal.`,
        )
      }
    }

    const done = sources.find((source) => source.aborted)

    if (done) return AbortSignal.abort(done.reason)

    // The sources hold the new signal only weakly: one long-lived source (a server's
    // shutdown) shared by many short ones must not keep every signal made from it alive.
    const signal = newSignal()
    const held = new WeakRef(signal)
    const listeners = sources.map((source) => {
      const listener = () => {
        forget(listeners)

        const dependent = held.deref()

        if (dependent) abortSignal(dependent, source.reason)
      }

      source.addEventListener("abort", listener, { once: true })

      return [new WeakRef(source), listener]
    })

    collected.register(signal, listeners)

    return signal
  }

  [custom]() {
    return `${this.constructor.name} ${inspect({ aborted: this.#aborted })}`
  }
}

tag(AbortSignal, "AbortSignal")

export class AbortController {
  #signal = newSignal()

  get signal() {
    return this.#signal
  }

  abort(reason = undefined) {
    abortSignal(this.#signal, reason)
  }

  [custom]() {
    return `${this.constructor.name} ${inspect({ signal: this.#signal })}`
  }
}

tag(AbortController, "AbortController")
