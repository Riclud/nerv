// The web's streams for plain chunks. ReadableStream: a source pulled when a reader waits,
// a queue in between, one reader at a time, `for await`, `tee` and piping. WritableStream:
// writes queued and handed to the sink one at a time, with `ready` for backpressure.
// TransformStream between the two, and the text encoding streams. Byte streams with BYOB
// readers are not here yet.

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
      if (!cancel) {
        reader.releaseLock()

        return { value, done: true }
      }

      try {
        await reader.cancel(value)
      } catch {
        // A stream that failed already has nothing left to cancel; the loop has its error.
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

export class CountQueuingStrategy {
  constructor({ highWaterMark }) {
    this.highWaterMark = highWaterMark
  }

  size() {
    return 1
  }
}

export class ByteLengthQueuingStrategy {
  constructor({ highWaterMark }) {
    this.highWaterMark = highWaterMark
  }

  size(chunk) {
    return chunk.byteLength
  }
}

let writableOf

export class WritableStreamDefaultController {
  #stream

  constructor(token, stream) {
    if (token !== CREATE) throw new TypeError("Illegal constructor")

    this.#stream = stream
  }

  error(reason) {
    writableOf(this.#stream).fail(reason)
  }

  get signal() {
    return writableOf(this.#stream).abortSignal
  }
}

tag(WritableStreamDefaultController, "WritableStreamDefaultController")

// A writable stream's state: the writes wait in a queue and go to the sink one at a time.
class Sink {
  state = "writable"
  error_ = undefined
  queue = []
  queued = 0
  writing = false
  closing = null
  writer = null
  started = false
  readyWaiters = []

  constructor(sink, highWaterMark, size) {
    this.sink = sink
    this.highWaterMark = highWaterMark
    this.size = size
    this.aborter = new AbortController()
    this.abortSignal = this.aborter.signal
    this.closed = defer()
    quiet(this.closed.promise)
  }

  desiredSize() {
    if (this.state === "errored") return null

    if (this.state === "closed") return 0

    return this.highWaterMark - this.queued
  }

  // Called in the constructor, as the standard has it; writes wait for what it gives back.
  start(controller) {
    this.controller = controller

    let started

    try {
      started = this.sink.start?.(controller)
    } catch (error) {
      this.fail(error)

      return
    }

    Promise.resolve(started).then(
      () => {
        this.started = true
        this.advance()
      },
      (error) => this.fail(error),
    )
  }

  write(chunk) {
    if (this.state === "errored") return Promise.reject(this.error_)

    if (this.state !== "writable" || this.closing) return Promise.reject(new TypeError("the stream is closed"))

    let size

    try {
      size = Number(this.size(chunk))
    } catch (error) {
      this.fail(error)

      return Promise.reject(error)
    }

    const request = defer()

    this.queue.push({ chunk, size, request })
    this.queued += size
    this.advance()

    return request.promise
  }

  close() {
    if (this.state === "errored") return Promise.reject(this.error_)

    if (this.state !== "writable" || this.closing) return Promise.reject(new TypeError("the stream is closing or closed"))

    this.closing = defer()
    this.advance()

    return this.closing.promise
  }

  // Hands the next queued chunk to the sink, or closes it once the queue is empty.
  advance() {
    if (!this.started || this.writing || this.state !== "writable") return

    const next = this.queue.shift()

    if (!next) {
      if (this.closing) this.finishClose()

      this.wakeReady()

      return
    }

    this.writing = true

    Promise.resolve()
      .then(() => this.sink.write?.(next.chunk, this.controller))
      .then(
        () => {
          this.writing = false
          this.queued -= next.size
          next.request.resolve()
          this.wakeReady()
          this.advance()
        },
        (error) => {
          this.writing = false
          next.request.reject(error)
          this.fail(error)
        },
      )
  }

  finishClose() {
    Promise.resolve()
      .then(() => this.sink.close?.())
      .then(
        () => {
          this.state = "closed"
          this.closing.resolve()
          this.closed.resolve()
        },
        (error) => {
          this.closing.reject(error)
          this.fail(error)
        },
      )
  }

  fail(reason) {
    if (this.state === "errored" || this.state === "closed") return

    this.state = "errored"
    this.error_ = reason

    for (const { request } of this.queue.splice(0)) request.reject(reason)

    this.closing?.reject(reason)
    this.closed.reject(reason)
    this.wakeReady()
  }

  abort(reason) {
    if (this.state === "closed" || this.state === "errored") return Promise.resolve()

    this.aborter.abort(reason)
    this.fail(reason)

    return Promise.resolve(this.sink.abort?.(reason)).then(() => undefined)
  }

  // The writer's `ready` resolves when the queue has room again.
  ready() {
    const desired = this.desiredSize()

    if (desired === null) return Promise.reject(this.error_)

    if (desired > 0 || this.state !== "writable") return Promise.resolve()

    const waiter = defer()

    this.readyWaiters.push(waiter)

    return waiter.promise
  }

  wakeReady() {
    if (this.state === "errored") {
      for (const waiter of this.readyWaiters.splice(0)) waiter.reject(this.error_)

      return
    }

    if (this.desiredSize() <= 0) return

    for (const waiter of this.readyWaiters.splice(0)) waiter.resolve()
  }
}

export class WritableStream {
  #sink

  constructor(sink = {}, strategy = {}) {
    const { highWaterMark = 1, size = () => 1 } = strategy ?? {}

    this.#sink = new Sink(sink ?? {}, Number(highWaterMark), size)
    this.#sink.start(new WritableStreamDefaultController(CREATE, this))
  }

  static {
    writableOf = (stream) => stream.#sink
  }

  get locked() {
    return this.#sink.writer !== null
  }

  getWriter() {
    return new WritableStreamDefaultWriter(this)
  }

  abort(reason = undefined) {
    if (this.locked) return Promise.reject(new TypeError("a locked stream cannot be aborted"))

    return this.#sink.abort(reason)
  }

  close() {
    if (this.locked) return Promise.reject(new TypeError("a locked stream cannot be closed"))

    return this.#sink.close()
  }
}

tag(WritableStream, "WritableStream")

export class WritableStreamDefaultWriter {
  #stream

  constructor(stream) {
    if (!(stream instanceof WritableStream)) throw new TypeError("a writer needs a WritableStream")

    const sink = writableOf(stream)

    if (sink.writer) throw new TypeError("the stream is locked to a writer")

    sink.writer = this
    this.#stream = stream
  }

  #sink() {
    if (!this.#stream) throw new TypeError("the writer was released")

    return writableOf(this.#stream)
  }

  get closed() {
    return this.#stream ? writableOf(this.#stream).closed.promise : Promise.reject(new TypeError("the writer was released"))
  }

  get ready() {
    try {
      return this.#sink().ready()
    } catch (error) {
      return Promise.reject(error)
    }
  }

  get desiredSize() {
    return this.#sink().desiredSize()
  }

  write(chunk) {
    try {
      return this.#sink().write(chunk)
    } catch (error) {
      return Promise.reject(error)
    }
  }

  close() {
    try {
      return this.#sink().close()
    } catch (error) {
      return Promise.reject(error)
    }
  }

  abort(reason = undefined) {
    try {
      return this.#sink().abort(reason)
    } catch (error) {
      return Promise.reject(error)
    }
  }

  releaseLock() {
    if (!this.#stream) return

    writableOf(this.#stream).writer = null
    this.#stream = undefined
  }
}

tag(WritableStreamDefaultWriter, "WritableStreamDefaultWriter")

/**
 * Pipes every chunk into `destination`, waiting for each write; closes it at the end, and
 * aborts it (or cancels the source) when the other side fails, unless told not to.
 */
const pipe = async (source, destination, { preventClose = false, preventAbort = false, preventCancel = false, signal = undefined } = {}) => {
  const reader = source.getReader()
  const writer = destination.getWriter()

  let stopped = null

  const onAbort = () => {
    stopped = signal.reason
    void reader.cancel(signal.reason).catch(() => {})
  }

  signal?.throwIfAborted()
  signal?.addEventListener("abort", onAbort, { once: true })

  try {
    for (;;) {
      await writer.ready

      const { value, done } = await reader.read()

      if (stopped !== null) throw stopped

      if (done) break

      await writer.write(value)
    }

    if (!preventClose) await writer.close()
  } catch (error) {
    if (!preventAbort) await writer.abort(error).catch(() => {})

    if (!preventCancel) await reader.cancel(error).catch(() => {})

    throw error
  } finally {
    signal?.removeEventListener("abort", onAbort)
    reader.releaseLock()
    writer.releaseLock()
  }
}

Object.defineProperties(ReadableStream.prototype, {
  pipeTo: {
    value(destination, options = undefined) {
      if (this.locked) return Promise.reject(new TypeError("a locked stream cannot be piped"))

      if (!(destination instanceof WritableStream)) return Promise.reject(new TypeError("pipeTo takes a WritableStream"))

      return pipe(this, destination, options)
    },
    writable: true,
    configurable: true,
  },
  pipeThrough: {
    value({ writable, readable }, options = undefined) {
      quiet(this.pipeTo(writable, options))

      return readable
    },
    writable: true,
    configurable: true,
  },
  // Two streams that each give every chunk; the source is read once, as fast as the faster.
  tee: {
    value() {
      const reader = this.getReader()
      const controllers = []
      const cancelled = [false, false]

      let reading = null

      const pull = () => {
        reading ??= reader.read().then(({ value, done }) => {
          reading = null

          controllers.forEach((controller, index) => {
            if (cancelled[index]) return

            if (done) controller.close()
            else controller.enqueue(value)
          })
        }, (error) => controllers.forEach((controller) => controller.error(error)))

        return reading
      }

      const branch = (index) => {
        return new ReadableStream(
          {
            start: (controller) => {
              controllers[index] = controller
            },
            pull,
            cancel: (reason) => {
              cancelled[index] = true

              if (cancelled.every(Boolean)) return reader.cancel(reason)
            },
          },
          { highWaterMark: 0 },
        )
      }

      return [branch(0), branch(1)]
    },
    writable: true,
    configurable: true,
  },
})

export class TransformStreamDefaultController {
  #enqueue
  #error
  #terminate
  #desired

  constructor(token, enqueue, error, terminate, desired) {
    if (token !== CREATE) throw new TypeError("Illegal constructor")

    this.#enqueue = enqueue
    this.#error = error
    this.#terminate = terminate
    this.#desired = desired
  }

  get desiredSize() {
    return this.#desired()
  }

  enqueue(chunk) {
    this.#enqueue(chunk)
  }

  error(reason) {
    this.#error(reason)
  }

  terminate() {
    this.#terminate()
  }
}

tag(TransformStreamDefaultController, "TransformStreamDefaultController")

/**
 * A writable side and a readable side with `transform(chunk, controller)` between them.
 * A write waits while the readable side is full, so a slow reader slows the writer.
 */
export class TransformStream {
  constructor(transformer = {}, writableStrategy = {}, readableStrategy = { highWaterMark: 0 }) {
    let readableController
    let room = null
    // As the standard keeps it: on until the readable side pulls, and set again after each
    // chunk put there; a transform that puts nothing leaves it off for the next write.
    let backpressure = true

    const waitForRoom = () => {
      if (!backpressure) return Promise.resolve()

      room ??= defer()

      return room.promise
    }

    this.readable = new ReadableStream(
      {
        start: (controller) => {
          readableController = controller
        },
        pull: () => {
          backpressure = false
          room?.resolve()
          room = null
        },
        cancel: (reason) => this.writable.abort(reason).catch(() => {}),
      },
      readableStrategy,
    )

    const controller = new TransformStreamDefaultController(
      CREATE,
      (chunk) => {
        readableController.enqueue(chunk)
        backpressure = readableController.desiredSize <= 0
      },
      (reason) => {
        readableController.error(reason)
        void this.writable.abort(reason).catch(() => {})
      },
      () => readableController.close(),
      () => readableController.desiredSize,
    )

    const started = Promise.resolve(transformer.start?.(controller))

    this.writable = new WritableStream(
      {
        start: () => started,
        write: async (chunk) => {
          await waitForRoom()

          if (transformer.transform) {
            await transformer.transform(chunk, controller)

            return
          }

          controller.enqueue(chunk)
        },
        close: async () => {
          await transformer.flush?.(controller)

          try {
            readableController.close()
          } catch {
            // terminate() closed the readable side already.
          }
        },
        abort: (reason) => readableController.error(reason),
      },
      writableStrategy,
    )
  }
}

tag(TransformStream, "TransformStream")

export class TextEncoderStream extends TransformStream {
  constructor() {
    const encoder = new TextEncoder()

    super({
      transform: (chunk, controller) => {
        const bytes = encoder.encode(String(chunk))

        if (bytes.length > 0) controller.enqueue(bytes)
      },
    })
  }

  get encoding() {
    return "utf-8"
  }
}

export class TextDecoderStream extends TransformStream {
  #decoder

  constructor(label = "utf-8", options = {}) {
    const decoder = new TextDecoder(label, options)

    super({
      transform: (chunk, controller) => {
        const text = decoder.decode(chunk, { stream: true })

        if (text) controller.enqueue(text)
      },
      flush: (controller) => {
        const text = decoder.decode()

        if (text) controller.enqueue(text)
      },
    })

    this.#decoder = decoder
  }

  get encoding() {
    return this.#decoder.encoding
  }

  get fatal() {
    return this.#decoder.fatal
  }

  get ignoreBOM() {
    return this.#decoder.ignoreBOM
  }
}
