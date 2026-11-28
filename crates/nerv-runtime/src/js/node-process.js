import { args, cwd, env, execPath, exit, scriptPath, stderr, stdin, stdout } from "nerv:process"
import { opSync } from "nerv:internal/ops"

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

    stream.write(typeof chunk === "string" ? chunk : new TextDecoder().decode(chunk))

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
  // Read with `for await`; Node's event style (`on("data")`) is not here.
  stdin: {
    fd: 0,
    isTTY: stdin.isTerminal,
    [Symbol.asyncIterator]: () => stdin[Symbol.asyncIterator](),
    setEncoding() {
      return this
    },
  },
  stdout: nodeStream(stdout, 1),
  stderr: nodeStream(stderr, 2),
  [Symbol.toStringTag]: "process",
}
