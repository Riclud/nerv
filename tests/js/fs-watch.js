// Prints the same in Node 26 and nerv: the sorted set of names seen, not how many events came.
import { mkdirSync, mkdtempSync, renameSync, rmSync, watch, writeFileSync } from "node:fs"
import { watch as watchPromises } from "node:fs/promises"
import { tmpdir } from "node:os"
import { join } from "node:path"

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms))

const root = mkdtempSync(join(tmpdir(), "nerv-watch-"))

try {
  watch(join(root, "missing"))
} catch (error) {
  console.log("missing:", error.code)
}

const seen = new Set()
const kinds = new Set()
const watcher = watch(root, { recursive: true }, (eventType, filename) => {
  kinds.add(eventType)
  seen.add(filename)
})

watcher.on("close", () => console.log("closed"))

await sleep(100)
writeFileSync(join(root, "a.txt"), "one")
await sleep(100)
writeFileSync(join(root, "a.txt"), "two")
await sleep(100)
mkdirSync(join(root, "sub"))
await sleep(100)
writeFileSync(join(root, "sub", "b.txt"), "three")
await sleep(100)
renameSync(join(root, "a.txt"), join(root, "c.txt"))
await sleep(200)

watcher.close()
console.log([...seen].sort().join(" "))
console.log([...kinds].sort().join(" "))

const later = []
const controller = new AbortController()

const reading = (async () => {
  try {
    for await (const { eventType, filename } of watchPromises(root, { signal: controller.signal })) {
      later.push(`${eventType}:${filename}`)
      controller.abort()
    }
  } catch (error) {
    console.log("promises:", error.name, error.code)
  }
})()

await sleep(100)
writeFileSync(join(root, "d.txt"), "four")
await reading
console.log(later.length > 0 && later[0].endsWith(":d.txt"))

rmSync(root, { recursive: true })
console.log("done")
