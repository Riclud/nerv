// ReadableStream as the standard has it for plain chunks: a source that is pulled when a
// reader waits, a queue in between, one reader at a time, and `for await` over it. Byte
// streams with BYOB readers, `tee` and piping are not here yet.

const CREATE = Symbol("create")

const tag = (type, name) => {
  Object.defineProperty(type.prototype, Symbol.toStringTag, { value: name, configurable: true })
}

const defer = () => {
  let resolve
  let reject

  const promise = new Promise((yes, no) => {
    resolve = yes
    reject = no
  })

  return { promise, resolve, reject }
}

// A promise rejected only to be looked at later must not count as unhandled.
const quiet = (promise) => {
  promise.catch(() => {})

  return promise
}

let machineOf
let lock
let unlock

export class ReadableStreamDefaultController {
  #stream

  constructor(token, stream) {
    if (token !== CREATE) throw new TypeError("Illegal constructor")

    this.#stream = stream
  }

  get desiredSize() {
    return machineOf(this.#stream).desiredSize()
  }

  enqueue(chunk) {
    machineOf(this.#stream).enqueue(chunk)
  }

  close() {
    machineOf(this.#stream).requestClose()
  }

  error(reason) {
    machineOf(this.#stream).error(reason)
  }
}

tag(ReadableStreamDefaultController, "ReadableStreamDefaultController")

// The state of one stream: what the standard calls its internal slots.
class Machine {
  state = "readable"
  error_ = undefined
  queue = []
  queued = 0
  reader = null
  disturbed = false
  started = false
  pulling = false
  pullAgain = false
  closing = false

  constructor(source, highWaterMark, size) {
    this.source = source
    this.highWaterMark = highWaterMark
    this.size = size
  }

  desiredSize() {
    if (this.state === "errored") return null

    if (this.state === "closed") return 0

    return this.highWaterMark - this.queued
  }

  enqueue(chunk) {
    if (this.closing || this.state !== "readable") {
      throw new TypeError("the stream is closed and takes no more chunks")
    }

    const waiting = this.reader?.requests.shift()

    if (waiting) {
      waiting.resolve({ value: chunk, done: false })
      this.pullIfNeeded()

      return
    }

    let size

    try {
      size = Number(this.size(chunk))
    } catch (error) {
      this.error(error)
      throw error
    }

    if (!(size >= 0) || size === Infinity) {
      const error = new RangeError("a chunk size must be a finite number of zero or more")

      this.error(error)
      throw error
    }

    this.queue.push({ chunk, size })
    this.queued += size
    this.pullIfNeeded()
  }

  requestClose() {
    if (this.closing || this.state !== "readable") {
      throw new TypeError("the stream is already closed")
    }

    this.closing = true

    if (this.queue.length === 0) this.finishClose()
  }

  finishClose() {
    this.state = "closed"

    const reader = this.reader

    if (!reader) return

    for (const request of reader.requests.splice(0)) request.resolve({ value: undefined, done: true })

    reader.closed.resolve()
  }

  error(reason) {
    if (this.state !== "readable") return

    this.state = "errored"
    this.error_ = reason
    this.queue = []
    this.queued = 0

    const reader = this.reader

    if (!reader) return

    for (const request of reader.requests.splice(0)) request.reject(reason)

    reader.closed.reject(reason)
  }

  read() {
    this.disturbed = true

    if (this.queue.length > 0) {
      const { chunk, size } = this.queue.shift()

      this.queued -= size

      if (this.closing && this.queue.length === 0) {
        this.finishClose()
      } else {
        this.pullIfNeeded()
      }

      return Promise.resolve({ value: chunk, done: false })
    }

    if (this.state === "closed") return Promise.resolve({ value: undefined, done: true })

    if (this.state === "errored") return Promise.reject(this.error_)

    const request = defer()

    this.reader.requests.push(request)
    this.pullIfNeeded()

    return request.promise
  }

  cancel(reason) {
    this.disturbed = true

    if (this.state === "closed") return Promise.resolve()

    if (this.state === "errored") return Promise.reject(this.error_)

    this.queue = []
    this.queued = 0
    this.finishClose()

    try {
      return Promise.resolve(this.source.cancel?.(reason)).then(() => undefined)
    } catch (error) {
      return Promise.reject(error)
    }
  }

  start(controller) {
    this.controller = controller

    let started

    try {
      started = this.source.start?.(controller)
    } catch (error) {
      this.error(error)

      return
    }

    Promise.resolve(started).then(
      () => {
        this.started = true
        this.pullIfNeeded()
      },
      (error) => this.error(error),
    )
  }

  // Pulls while someone waits for a chunk or the queue is below its high water mark, and
  // never runs two pulls at once: a pull asked for during one runs right after it.
  pullIfNeeded() {
    if (!this.started || this.closing || this.state !== "readable" || !this.source.pull) return

    const waiting = (this.reader?.requests.length ?? 0) > 0

    if (!waiting && this.desiredSize() <= 0) return

    if (this.pulling) {
      this.pullAgain = true

      return
    }

    this.pulling = true

    let pulled

    try {
      pulled = this.source.pull(this.controller)
    } catch (error) {
      this.error(error)

      return
    }

    Promise.resolve(pulled).then(
      () => {
        this.pulling = false

        if (!this.pullAgain) return

        this.pullAgain = false
        this.pullIfNeeded()
      },
      (error) => this.error(error),
    )
  }
}

export class ReadableStream {
  #machine

  constructor(source = {}, strategy = {}) {
    if (source === null || typeof source !== "object") {
      throw new TypeError("the source of a stream must be an object")
    }

    if (source.type !== undefined && String(source.type) !== "bytes") {
      throw new RangeError(`${source.type} is not a stream type`)
    }

    const { highWaterMark = 1, size = () => 1 } = strategy ?? {}
    const mark = Number(highWaterMark)

    if (Number.isNaN(mark) || mark < 0) {
      throw new RangeError("the high water mark must be a number of zero or more")
    }

    if (typeof size !== "function") throw new TypeError("the size of a strategy must be a function")

    this.#machine = new Machine(source, mark, size)
    this.#machine.start(new ReadableStreamDefaultController(CREATE, this))
  }

  static {
    machineOf = (stream) => stream.#machine

    lock = (stream, reader) => {
      if (stream.#machine.reader) throw new TypeError("the stream is locked to a reader")

      stream.#machine.reader = reader
    }

    unlock = (stream) => {
      stream.#machine.reader = null
    }
  }

  /** A stream of the values of a sync or async iterable. */
  static from(iterable) {
    if (iterable instanceof ReadableStream) return iterable

    const iterator = iterable?.[Symbol.asyncIterator]?.() ?? iterable?.[Symbol.iterator]?.()

    if (!iterator) throw new TypeError("ReadableStream.from takes an iterable")

    return new ReadableStream(
      {
        async pull(controller) {
          const { value, done } = await iterator.next()

          if (done) {
            controller.close()

            return
          }

          controller.enqueue(await value)
        },
        async cancel(reason) {
          await iterator.return?.(reason)
        },
      },
      { highWaterMark: 0 },
    )
  }

  get locked() {
    return this.#machine.reader !== null
  }

  cancel(reason = undefined) {
    if (this.locked) return Promise.reject(new TypeError("a locked stream cannot be cancelled"))

    return this.#machine.cancel(reason)
  }

  getReader({ mode = undefined } = {}) {
    if (mode !== undefined) {
      throw new TypeError(`${mode} readers are not supported; only the default one is`)
    }

    return new ReadableStreamDefaultReader(this)
  }

  values({ preventCancel = false } = {}) {
    const reader = this.getReader()

    const finish = async (value, cancel) => {
      if (cancel) {
        await reader.cancel(value)
      } else {
        reader.releaseLock()
      }

      return { value, done: true }
    }

    return {
      async next() {
        const result = await reader.read()

        if (result.done) reader.releaseLock()

        return result
      },
      return(value) {
        return finish(value, !preventCancel)
      },
      [Symbol.asyncIterator]() {
        return this
      },
    }
  }

  [Symbol.asyncIterator](options = undefined) {
    return this.values(options)
  }
}

tag(ReadableStream, "ReadableStream")

export class ReadableStreamDefaultReader {
  #stream
  #requests = []
  #closed = defer()

  constructor(stream) {
    if (!(stream instanceof ReadableStream)) throw new TypeError("a reader needs a ReadableStream")

    lock(stream, this.#slots())
    this.#stream = stream

    const machine = machineOf(stream)

    quiet(this.#closed.promise)

    if (machine.state === "closed") this.#closed.resolve()

    if (machine.state === "errored") this.#closed.reject(machine.error_)
  }

  // What the stream keeps of its reader: the reads that wait and the `closed` promise.
  #slots() {
    return { requests: this.#requests, closed: this.#closed }
  }

  get closed() {
    return this.#closed.promise
  }

  read() {
    if (!this.#stream) return Promise.reject(new TypeError("the reader was released"))

    return machineOf(this.#stream).read()
  }

  cancel(reason = undefined) {
    if (!this.#stream) return Promise.reject(new TypeError("the reader was released"))

    return machineOf(this.#stream).cancel(reason)
  }

  releaseLock() {
    const stream = this.#stream

    if (!stream) return

    const released = new TypeError("the reader was released")

    for (const request of this.#requests.splice(0)) request.reject(released)

    // A `closed` that already settled stays as it was seen; from now on it reads as released.
    if (machineOf(stream).state !== "readable") {
      this.#closed = defer()
      quiet(this.#closed.promise)
    }

    this.#closed.reject(released)
    unlock(stream)
    this.#stream = undefined
  }
}

tag(ReadableStreamDefaultReader, "ReadableStreamDefaultReader")

/** Whether anything has read from or cancelled the stream; a body read so is used up. */
export const isDisturbed = (stream) => machineOf(stream).disturbed

/** Every chunk of the stream, as one Uint8Array; a single chunk is taken as it is. */
export const readAllBytes = async (stream) => {
  const chunks = []

  let length = 0

  for await (const chunk of stream) {
    if (!(chunk instanceof Uint8Array)) throw new TypeError("a body stream must give Uint8Arrays")

    chunks.push(chunk)
    length += chunk.byteLength
  }

  if (chunks.length === 1) return chunks[0]

  const bytes = new Uint8Array(length)

  let offset = 0

  for (const chunk of chunks) {
    bytes.set(chunk, offset)
    offset += chunk.byteLength
  }

  return bytes
}
