import { exists, watch } from "nerv:fs"
import { App, setManifest } from "pulsar"
import { createNervPlatform } from "../platform/nerv.ts"
import { createRuntime } from "./core.ts"
import { loadManifestFromDisk } from "./manifest.ts"
import { dirname, join, resolve } from "./path-text.ts"
import { runtimeInfo } from "./protocol.ts"
import { createStdioTransport } from "./stdio.ts"

const keepAlive = setInterval(() => {}, 1 << 30)

void keepAlive

const info = runtimeInfo()

const transport = createStdioTransport()
const platform = createNervPlatform()
const bundled = process.env.PULSAR_BUNDLED === "1"
const appDir = resolve(process.env.PULSAR_APP ?? "examples/hello")
const manifest = await loadManifestFromDisk(appDir)

setManifest(manifest)

const runtime = createRuntime({
  transport,
  platform,
  manifest,
  info,
  onClose: () => process.exit(0),
})

const formatLogArg = (value: unknown): string => {
  if (typeof value === "string") return value
  if (value instanceof Error) return value.stack ?? value.message

  try {
    return JSON.stringify(value)
  } catch {
    return String(value)
  }
}

const emitLog = (level: string, args: unknown[]): void => {
  const message = args.map(formatLogArg).join(" ")

  process.stderr.write(`[${level}] ${message}\n`)
  runtime.send({ jsonrpc: "2.0", method: "__log", params: { level, source: "js", message } })
}

console.log = (...args: unknown[]) => emitLog("log", args)
console.info = (...args: unknown[]) => emitLog("info", args)
console.debug = (...args: unknown[]) => emitLog("debug", args)
console.error = (...args: unknown[]) => emitLog("error", args)
console.warn = (...args: unknown[]) => emitLog("warn", args)

const testCrashMs = Number(process.env.PULSAR_TEST_CRASH_MS ?? 0)

if (testCrashMs > 0) setTimeout(() => process.exit(3), testCrashMs)

process.on("uncaughtException", (e) => runtime.reportError("uncaughtException", e))
process.on("unhandledRejection", (e) => runtime.reportError("unhandledRejection", e))

runtime.start()

const testData = process.env.PULSAR_TEST_DATA

if (testData) transport.sendBinary(1, Buffer.from(testData, "utf8"))

export const wireApp = (): void => {
  const app = App.current
  const bigItems = Number(process.env.PULSAR_TEST_BIG_ITEMS ?? 0)

  if (app && bigItems > 0) {
    app.store.set(
      "big",
      Array.from({ length: bigItems }, (_, i) => `item-${i}`),
    )
  }

  runtime.wireApp()
}

const setupReloadWatcher = (): void => {
  if (!process.env.PULSAR_WATCH || process.env.PULSAR_RELOAD_FILE) return

  const ignored = (name: string | null) =>
    !name || name === "storage.json" || name.startsWith(".") || name.endsWith(".lock") || name.endsWith(".qml")

  let timer: ReturnType<typeof setTimeout> | null = null

  const schedule = () => {
    if (timer) return

    timer = setTimeout(() => {
      timer = null
      console.error(`[pulsar] change detected; reloading`)
      runtime.send({ jsonrpc: "2.0", method: "__reload" })
    }, 150)
  }

  const dirs: Array<{ path: string; recursive: boolean }> = [
    { path: appDir, recursive: false },
    { path: dirname(resolve(appDir, manifest?.main ?? "main.ts")), recursive: true },
    { path: join(appDir, "ui"), recursive: false },
    { path: join(appDir, "shaders"), recursive: false },
    { path: resolve(import.meta.dir, ".."), recursive: true },
  ]

  for (const d of dirs) {
    try {
      watch(
        d.path,
        (events) => {
          for (const [, filename] of events) if (!ignored(filename)) schedule()
        },
        { recursive: d.recursive },
      )
    } catch {
      // The folder may not exist, such as an app without ui/.
    }
  }
}

if (!bundled) {
  const main = manifest?.main ?? ((await exists(join(appDir, "main.tsx"))) ? "main.tsx" : "main.ts")
  const entryTs = resolve(appDir, main)
  const entry = (await exists(entryTs)) ? entryTs : resolve(appDir, "main.js")

  try {
    await import(entry)
  } catch (e) {
    runtime.reportError("load " + entry, e)
  }

  wireApp()
}

setupReloadWatcher()
