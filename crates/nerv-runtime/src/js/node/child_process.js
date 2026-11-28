import { spawn as start, spawnSync as runSync } from "nerv:process"
import { EventEmitter } from "node:events"

// Node's child_process on nerv:process: spawn with its events and pipes, spawnSync, and the
// exec helpers that run through them. A shell, IPC and file descriptors in `stdio` are not
// here; `detached` and `unref` change nothing yet.

const MODES = ["pipe", "ignore", "inherit"]

// `stdio` as three modes: one for all, or one each; Node's default is a pipe for each.
const modesOf = (stdio = "pipe") => {
  const modes = typeof stdio === "string" ? [stdio, stdio, stdio] : [...stdio, "pipe", "pipe", "pipe"].slice(0, 3)

  for (const mode of modes) {
    if (!MODES.includes(mode ?? "pipe")) throw new TypeError(`nerv's child_process takes "pipe", "ignore" or "inherit" in stdio, not ${String(mode)}`)
  }

  return modes.map((mode) => mode ?? "pipe")
}

const optionsOf = (options) => {
  if (options?.shell) throw new TypeError("nerv's child_process has no shell option yet; run sh -c yourself")

  const [stdin, stdout, stderr] = modesOf(options?.stdio)

  return { cwd: options?.cwd, env: options?.env, stdin, stdout, stderr }
}

// `spawn(command, options)` leaves the arguments out.
const split = (args, options) => {
  if (Array.isArray(args)) return [args, options]

  return [[], args]
}

const bufferOf = (bytes) => Buffer.from(bytes.buffer, bytes.byteOffset, bytes.byteLength)

// A pipe out of the child, in Node's event style; it starts flowing once the child is up.
class Output extends EventEmitter {
  #decoder = null

  setEncoding(encoding = "utf8") {
    this.#decoder = new TextDecoder(encoding)

    return this
  }

  async flow(stream) {
    for await (const piece of stream) this.emit("data", this.#decoder ? this.#decoder.decode(piece, { stream: true }) : bufferOf(piece))

    this.emit("end")
    this.emit("close")
  }
}

// A pipe into the child: writes wait for the child to be up and go in order.
class Input extends EventEmitter {
  #ready
  #last

  constructor(ready) {
    super()
    this.#ready = ready
    this.#last = ready
  }

  write(data, encoding = undefined, callback = undefined) {
    const done = typeof encoding === "function" ? encoding : callback

    this.#last = this.#last.then(() => this.#ready).then((stdin) => stdin?.write(data))
    void this.#last.then(() => done?.(null), (error) => (done ? done(error) : this.emit("error", error)))

    return true
  }

  end(data = undefined, callback = undefined) {
    if (typeof data === "function") return this.end(undefined, data)

    if (data !== undefined) this.write(data)

    this.#last = this.#last.then(() => this.#ready).then((stdin) => stdin?.end())
    void this.#last.then(() => {
      callback?.()
      this.emit("finish")
    }, (error) => this.emit("error", error))

    return this
  }
}

export class ChildProcess extends EventEmitter {
  pid = undefined
  exitCode = null
  signalCode = null
  killed = false
  stdin = null
  stdout = null
  stderr = null
  #running = null
  #kill = null

  /** Started by spawn(); `ready` settles with the running program or the failure to start. */
  start(ready, modes) {
    const stdin = ready.then((running) => running.stdin, () => null)

    if (modes[0] === "pipe") this.stdin = new Input(stdin)
    if (modes[1] === "pipe") this.stdout = new Output()
    if (modes[2] === "pipe") this.stderr = new Output()

    void this.#run(ready)
  }

  async #run(ready) {
    let running

    try {
      running = await ready
    } catch (error) {
      this.emit("error", error)
      this.emit("close", -2, null)

      return
    }

    this.#running = running
    this.pid = running.pid
    this.emit("spawn")

    if (this.#kill !== null) this.kill(this.#kill)

    const flowing = [
      this.stdout?.flow(running.stdout),
      this.stderr?.flow(running.stderr),
    ]

    await running.exited

    this.exitCode = running.exitCode
    this.signalCode = running.signalCode
    this.emit("exit", this.exitCode, this.signalCode)

    await Promise.all(flowing)

    this.emit("close", this.exitCode, this.signalCode)
  }

  kill(signal = "SIGTERM") {
    if (this.exitCode !== null || this.signalCode !== null) return false

    this.killed = true

    if (this.#running === null) {
      this.#kill = signal

      return true
    }

    this.#running.kill(signal)

    return true
  }

  ref() {
    return this
  }

  unref() {
    return this
  }
}

/** Starts `command`; the ChildProcess is there at once, `spawn` or `error` follows. */
export const spawn = (command, args = [], options = {}) => {
  const [list, rest] = split(args, options)
  const shaped = optionsOf(rest)
  const child = new ChildProcess()

  child.start(start(command, list, shaped), [shaped.stdin, shaped.stdout, shaped.stderr])

  return child
}

/** Runs `command` to its end: `{ pid, status, signal, stdout, stderr, output, error }`. */
export const spawnSync = (command, args = [], options = {}) => {
  const [list, rest] = split(args, options)
  const shaped = optionsOf(rest)
  const encoding = rest?.encoding === "buffer" ? undefined : rest?.encoding
  const shape = (bytes) => {
    if (bytes === null || bytes === undefined) return null

    return encoding ? new TextDecoder(encoding).decode(bytes) : bufferOf(bytes)
  }

  let ran

  try {
    ran = runSync(command, list, { ...shaped, input: rest?.input })
  } catch (error) {
    return { pid: 0, output: null, stdout: null, stderr: null, status: null, signal: null, error }
  }

  const stdout = shape(ran.stdout)
  const stderr = shape(ran.stderr)

  return { pid: 0, output: [null, stdout, stderr], stdout, stderr, status: ran.code, signal: ran.signal }
}

/** The output of `command`; a failure or a non-zero status throws, as in Node. */
export const execFileSync = (command, args = [], options = {}) => {
  const [list, rest] = split(args, options)
  const result = spawnSync(command, list, { stdio: ["pipe", "pipe", "inherit"], ...rest })

  if (result.error) throw result.error

  if (result.status !== 0) {
    throw Object.assign(new Error(`Command failed: ${[command, ...list].join(" ")}`), {
      status: result.status,
      signal: result.signal,
      stdout: result.stdout,
      stderr: result.stderr,
    })
  }

  return result.stdout
}

/** A command line run by `sh -c`. */
export const execSync = (command, options = {}) => execFileSync("/bin/sh", ["-c", command], options)

export default { ChildProcess, execFileSync, execSync, spawn, spawnSync }
