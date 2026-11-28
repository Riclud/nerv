import { args, cwd, env, execPath, exit, scriptPath, stderr, stdin, stdout } from "nerv:process"
import { EventEmitter } from "node:events"
import { onUncaught } from "nerv:internal/control"
import { cancellableOp, op, opSync } from "nerv:internal/ops"

// The global `process` of Node, for packages that read it (`process.env.NODE_ENV` above
// all). Only what nerv really has is here; nerv:process is the module to import.

const { platform, arch, pid } = opSync("process.platform")

const SIGNALS = { SIGHUP: 1, SIGINT: 2, SIGQUIT: 3, SIGABRT: 6, SIGKILL: 9, SIGPIPE: 13, SIGALRM: 14, SIGTERM: 15 }

const NS_PER_MS = 1_000_000

const hrtime = (previous = undefined) => {
  const ns = Math.round(performance.now() * NS_PER_MS)
  const now = [Math.floor(ns / 1e9), ns % 1e9]

  if (!previous) return now

  const seconds = now[0] - previous[0]
  const nanos = now[1] - previous[1]

  return nanos < 0 ? [seconds - 1, nanos + 1e9] : [seconds, nanos]
}

hrtime.bigint = () => BigInt(Math.round(performance.now() * NS_PER_MS))

// Node's writable stdout and stderr, as far as text goes: `write` with its callback, and
// `isTTY`, which tools check before they print colours.
const nodeStream = (stream, fd) => ({
  fd,
  isTTY: stream.isTerminal,
  writable: true,
  write(chunk, encoding = undefined, callback = undefined) {
    const done = typeof encoding === "function" ? encoding : callback

    stream.write(chunk)

    if (done) queueMicrotask(() => done(null))

    return true
  },
  end(chunk = undefined) {
    if (chunk !== undefined) this.write(chunk)
  },
  on() {
    return this
  },
  once() {
    return this
  },
})

// Node's stdin in its event style: `on("data")` starts the reading, `pause` holds the
// pieces back until `resume`. The pieces are Buffers, or text after `setEncoding`.
const input = new EventEmitter()

let flowing = false
let reading = false
let waiting = null
let decoder = null

const pump = async () => {
  reading = true

  try {
    for await (const piece of stdin) {
      while (!flowing) await new Promise((resolve) => (waiting = resolve))

      input.emit("data", decoder ? decoder.decode(piece, { stream: true }) : Buffer.from(piece.buffer, piece.byteOffset, piece.byteLength))
    }

    input.emit("end")
    input.emit("close")
  } catch (error) {
    input.emit("error", error)
  }
}

const nodeStdin = {
  fd: 0,
  isTTY: stdin.isTerminal,
  on(name, listener) {
    input.on(name, listener)

    if (name === "data") this.resume()

    return this
  },
  once(name, listener) {
    input.once(name, listener)

    if (name === "data") this.resume()

    return this
  },
  off(name, listener) {
    input.off(name, listener)

    return this
  },
  removeListener(name, listener) {
    return this.off(name, listener)
  },
  resume() {
    flowing = true
    waiting?.()
    waiting = null

    if (!reading) void pump()

    return this
  },
  pause() {
    flowing = false

    return this
  },
  setEncoding(encoding = "utf8") {
    decoder = new TextDecoder(encoding)

    return this
  },
  [Symbol.asyncIterator]: () => stdin[Symbol.asyncIterator](),
}

// The errors that would end the program go to these events while a listener is there; a
// rejection nobody listens for becomes an uncaught exception, as in Node.
const events = new EventEmitter()

const UNCAUGHT = "uncaughtException"
const UNHANDLED = "unhandledRejection"

let watching = false

const fatal = (error) => {
  console.error(error)
  exit(1)
}

const dispatch = (error, origin) => {
  if (origin === "rejection" && events.listenerCount(UNHANDLED) > 0) {
    // Node gives the promise too; the engine does not say which one it was.
    events.emit(UNHANDLED, error, undefined)

    return
  }

  if (events.listenerCount(UNCAUGHT) === 0) {
    fatal(error)

    return
  }

  events.emit(UNCAUGHT, error, origin === "rejection" ? UNHANDLED : UNCAUGHT)
}

// A signal is listened for while the script has a listener for it. The wait does not keep
// the program alive, as in Node.
const signals = new Map()

const stopSignal = (name) => {
  const state = signals.get(name)

  if (!state) return

  signals.delete(name)
  state.closed = true
  state.cancel?.()

  if (state.id !== null) void op("res.close", state.id)
}

const watchSignal = (name) => {
  if (signals.has(name)) return

  const state = { id: null, closed: false, cancel: null }

  signals.set(name, state)

  void (async () => {
    try {
      state.id = await op("process.signalOpen", SIGNALS[name])
    } catch {
      // A signal that cannot be caught (SIGKILL) never arrives; Node throws on `on`, nerv ignores it.
      signals.delete(name)

      return
    }

    if (state.closed) return void op("res.close", state.id)

    while (!state.closed) {
      const waiting = cancellableOp("process.signalNext", state.id)

      state.cancel = waiting.cancel

      try {
        await waiting.promise
      } catch {
        // Cancelled when the last listener went away, or the resource was closed.
        return
      }

      state.cancel = null
      events.emit(name, name, SIGNALS[name])

      if (events.listenerCount(name) === 0) stopSignal(name)
    }
  })()
}

const listen = (name) => {
  if (name in SIGNALS) watchSignal(name)

  if (watching || (name !== UNCAUGHT && name !== UNHANDLED)) return

  watching = true
  onUncaught(dispatch)
}

export const process = {
  env: { ...env },
  argv: [execPath, scriptPath, ...args],
  argv0: "nerv",
  execArgv: [],
  execPath,
  platform,
  arch,
  pid,
  version: "v0.0.0",
  versions: { nerv: "0.1.0" },
  release: { name: "nerv" },
  exitCode: undefined,
  cwd,
  exit: (code = process.exitCode ?? 0) => exit(code),
  nextTick: (callback, ...rest) => queueMicrotask(() => callback(...rest)),
  kill: (pid, signal = "SIGTERM") => opSync("process.signal", pid, typeof signal === "number" ? signal : SIGNALS[signal] ?? 15),
  hrtime,
  stdin: nodeStdin,
  stdout: nodeStream(stdout, 1),
  stderr: nodeStream(stderr, 2),
  // Signals are raised; `exit` is kept but never raised.
  on(name, listener) {
    listen(name)
    events.on(name, listener)

    return this
  },
  once(name, listener) {
    listen(name)
    events.once(name, listener)

    return this
  },
  off(name, listener) {
    events.off(name, listener)

    if (name in SIGNALS && events.listenerCount(name) === 0) stopSignal(name)

    return this
  },
  removeListener(name, listener) {
    return this.off(name, listener)
  },
  addListener(name, listener) {
    return this.on(name, listener)
  },
  emit: (name, ...rest) => events.emit(name, ...rest),
  listenerCount: (name) => events.listenerCount(name),
  [Symbol.toStringTag]: "process",
}
