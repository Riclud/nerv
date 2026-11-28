import { exit as stop } from "nerv:internal/control"
import { write } from "nerv:internal/inspect"
import { op, opSync } from "nerv:internal/ops"

// The command line arguments after the script path.
export const args = opSync("process.args")

export const execPath = opSync("process.execPath")

export const scriptPath = opSync("process.scriptPath")

// A snapshot taken when the module is first imported; changing it changes nothing outside.
export const env = opSync("process.env")

export const cwd = () => opSync("process.cwd")

// Ends the program at once, as Node does: timers, running ops and the rest of the script are
// dropped, and no catch sees it. Under nerv test it throws instead, failing that test.
export const exit = (code = 0) => stop(opSync("process.exit", code))

// Text as it is, without the newline console.log adds; bytes go out as they are, so a
// binary protocol can be spoken over the pipe.
const writer = (stream, fd, terminal) => ({
  write: (data) => {
    if (typeof data === "string") {
      write(stream, data)

      return
    }

    opSync("process.write", fd, data instanceof Uint8Array ? data : new Uint8Array(data))
  },
  isTerminal: terminal,
})

const [, outIsTerminal, errIsTerminal] = opSync("process.terminals")

export const stdout = writer("out", 1, outIsTerminal)

export const stderr = writer("err", 2, errIsTerminal)

const CHUNK = 64 * 1024

// A pipe from the child as a stream of Uint8Arrays; it closes when the child closes it.
const readable = (id) => {
  return new ReadableStream(
    {
      async pull(controller) {
        const piece = await op("res.read", id, CHUNK)

        if (piece !== null) {
          controller.enqueue(piece)

          return
        }

        await op("res.close", id)
        controller.close()
      },
      cancel: () => op("res.close", id),
    },
    { highWaterMark: 0 },
  )
}

// The child's stdin: what is written goes in order; `end` closes it, so the child reads EOF.
const writable = (id) => {
  let last = Promise.resolve()

  return {
    write(data) {
      const bytes = typeof data === "string" ? new TextEncoder().encode(data) : data

      last = last.then(() => op("res.write", id, bytes))

      return last
    },
    end() {
      last = last.then(() => op("res.close", id))

      return last
    },
  }
}

const CREATE = Symbol("create")

/** A running program: its pipes, how it ended, and a way to stop it. */
export class Subprocess {
  #child
  #exit = null

  constructor(token, started) {
    if (token !== CREATE) throw new TypeError("programs are started with spawn()")

    this.pid = started.pid
    this.#child = started.child
    this.stdin = started.stdin === null ? null : writable(started.stdin)
    this.stdout = started.stdout === null ? null : readable(started.stdout)
    this.stderr = started.stderr === null ? null : readable(started.stderr)
    this.exited = op("process.wait", this.#child).then((exit) => {
      this.#exit = exit
      void op("res.close", this.#child)

      return exit.code ?? 128 + signalNumbers[exit.signal]
    })
  }

  /** The exit code once it ended, else null; null too when a signal ended it. */
  get exitCode() {
    return this.#exit?.code ?? null
  }

  /** The signal that ended it, like `SIGTERM`, else null. */
  get signalCode() {
    return this.#exit?.signal ?? null
  }

  get killed() {
    return this.#exit?.signal !== null && this.#exit?.signal !== undefined
  }

  kill(signal = "SIGTERM") {
    if (this.#exit) return

    try {
      opSync("process.kill", this.#child, this.pid, typeof signal === "number" ? signalNames[signal] : signal)
    } catch {
      // The program has ended and been closed meanwhile: there is nothing left to stop.
    }
  }
}

const signalNumbers = { SIGHUP: 1, SIGINT: 2, SIGQUIT: 3, SIGABRT: 6, SIGKILL: 9, SIGPIPE: 13, SIGALRM: 14, SIGTERM: 15 }

const signalNames = Object.fromEntries(Object.entries(signalNumbers).map(([name, number]) => [number, name]))

const optionsOf = ({ cwd, env, stdin = "ignore", stdout = "pipe", stderr = "inherit" } = {}) => {
  return { cwd: cwd === undefined ? undefined : String(cwd), env, stdin, stdout, stderr }
}

/**
 * Starts `command` with `args`. stdin is ignored, stdout piped and stderr inherited unless
 * the options say otherwise (`"pipe"`, `"inherit"`, `"ignore"`); `env` replaces the whole
 * environment.
 */
export const spawn = async (command, args = [], options = {}) => {
  const started = await op("process.spawn", String(command), args.map(String), optionsOf(options))

  return new Subprocess(CREATE, started)
}

/**
 * Runs `command` to its end, blocking the thread as Node's and Bun's do:
 * `{ code, signal, stdout, stderr }`, the output as bytes. `input` goes to its stdin.
 */
export const spawnSync = (command, args = [], options = {}) => {
  const { input, ...rest } = options
  const bytes = typeof input === "string" ? new TextEncoder().encode(input) : input

  return opSync("process.spawnSync", String(command), args.map(String), optionsOf(rest), bytes ?? null)
}

let input = null

/**
 * The program's standard input as a stream of Uint8Arrays, opened on first use. It is one
 * stream for the whole program: read it once, or take `text()` of all of it.
 */
export const stdin = {
  get stream() {
    input ??= new ReadableStream(
      {
        async pull(controller) {
          this.id ??= await op("process.stdin")

          const piece = await op("res.read", this.id, CHUNK)

          if (piece === null) {
            controller.close()

            return
          }

          controller.enqueue(piece)
        },
      },
      { highWaterMark: 0 },
    )

    return input
  },
  async text() {
    return new TextDecoder().decode(await this.bytes())
  },
  async bytes() {
    const pieces = []

    for await (const piece of this.stream) pieces.push(piece)

    return new Uint8Array(await new Blob(pieces).arrayBuffer())
  },
  [Symbol.asyncIterator]() {
    return this.stream[Symbol.asyncIterator]()
  },
  isTerminal: opSync("process.terminals")[0],
}
