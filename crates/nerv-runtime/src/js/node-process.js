import { args, cwd, env, execPath, exit, scriptPath } from "nerv:process"
import { opSync } from "nerv:internal/ops"

// The global `process` of Node, for packages that read it (`process.env.NODE_ENV` above
// all). Only what nerv really has is here; nerv:process is the module to import.

const { platform, arch, pid } = opSync("process.platform")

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
  hrtime,
  [Symbol.toStringTag]: "process",
}
