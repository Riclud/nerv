// Node's fs as nerv copies it, run in a fresh directory; node-fs.expected is what Node 26
// prints. Messages differ between the two, so only codes are shown.
import fs from "node:fs"
import { readFile as readPromise } from "node:fs/promises"
import { Buffer } from "node:buffer"

const show = (...values) => console.log(JSON.stringify(values))

const code = (call) => {
  try {
    call()
  } catch (error) {
    return error.code
  }

  return "no error"
}

fs.mkdirSync("tree/deep/er", { recursive: true })
fs.writeFileSync("tree/a.txt", "héllo")
fs.writeFileSync("tree/b.bin", Buffer.from([1, 2, 255]))
fs.appendFileSync("tree/a.txt", " more")
fs.appendFileSync("tree/a.txt", Buffer.from("!"))
fs.writeFileSync("tree/hex.txt", "6869", "hex")

show(fs.readFileSync("tree/a.txt", "utf8"), fs.readFileSync("tree/a.txt", { encoding: "utf8" }))
show(Buffer.isBuffer(fs.readFileSync("tree/b.bin")), [...fs.readFileSync("tree/b.bin")], fs.readFileSync("tree/hex.txt", "latin1"))
show(fs.readFileSync("tree/b.bin", "hex"), fs.readFileSync("tree/a.txt").toString("base64"))

show(fs.existsSync("tree"), fs.existsSync("tree/none"), fs.existsSync(Buffer.from("tree/a.txt")))
show(fs.readdirSync("tree"), fs.readdirSync("tree", { withFileTypes: true }).map((d) => [d.name, d.isFile(), d.isDirectory()]))

const stats = fs.statSync("tree/a.txt")

show(stats.isFile(), stats.isDirectory(), stats.size, stats.mtime instanceof Date, typeof stats.mtimeMs)
show(fs.statSync("tree/none", { throwIfNoEntry: false }), fs.lstatSync("tree").isDirectory())

fs.utimesSync("tree/a.txt", new Date(1_000_000), new Date(2_000_000))
show(fs.statSync("tree/a.txt").mtimeMs, fs.realpathSync("tree/deep/../a.txt") === fs.realpathSync("tree/a.txt"))

fs.renameSync("tree/hex.txt", "tree/moved.txt")
fs.copyFileSync("tree/moved.txt", "tree/copy.txt")
show(fs.readdirSync("tree"))

show(code(() => fs.readFileSync("tree/none")), code(() => fs.readdirSync("tree/a.txt")), code(() => fs.mkdirSync("tree")))
show(code(() => fs.rmSync("tree/none")), code(() => fs.rmSync("tree/none", { force: true })), code(() => fs.rmdirSync("tree")))
show(code(() => fs.accessSync("tree/a.txt")), code(() => fs.accessSync("tree/none")), code(() => fs.readFileSync({})))
show(fs.mkdirSync("tree/new/one", { recursive: true })?.endsWith("tree/new"), fs.mkdirSync("tree/new/one", { recursive: true }))

show(await fs.promises.readFile("tree/a.txt", "utf8"), (await readPromise("tree/b.bin")).length)
await fs.promises.writeFile("tree/p.txt", "promised")
await fs.promises.appendFile("tree/p.txt", Buffer.from([33]))
show(await fs.promises.readFile("tree/p.txt", "utf8"), (await fs.promises.stat("tree/p.txt")).size, await fs.promises.readdir("tree/deep"))
show(await fs.promises.rm("tree/none", { force: true }), await fs.promises.access("tree/p.txt"))

try {
  await fs.promises.readFile("tree/none")
} catch (error) {
  show(error.code)
}

const viaCallback = await new Promise((resolve) => fs.readFile("tree/a.txt", "utf8", (error, text) => resolve([error, text])))

show(viaCallback)
show(await new Promise((resolve) => fs.stat("tree/none", (error) => resolve(error.code))))
show(await new Promise((resolve) => fs.exists("tree/p.txt", resolve)))

fs.unlinkSync("tree/p.txt")
fs.rmSync("tree", { recursive: true })
show(fs.existsSync("tree"), fs.constants.F_OK, fs.constants.R_OK)

fs.mkdirSync("modes")
fs.writeFileSync("modes/run.sh", "#!/bin/sh\n", { mode: 0o755 })
fs.writeFileSync("modes/run.sh", "#!/bin/sh\necho again\n", { mode: 0o600 })
await fs.promises.writeFile("modes/p.txt", "x", { mode: 0o640 })
fs.chmodSync("modes/p.txt", "600")
await fs.promises.chmod("modes/run.sh", 0o700)
show((fs.statSync("modes/run.sh").mode & 0o777).toString(8), (fs.statSync("modes/p.txt").mode & 0o777).toString(8))
fs.rmSync("modes", { recursive: true })
