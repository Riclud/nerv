// Reading a file by position and in ranges: fs descriptors, promises.open and createReadStream.
// node-fs-ranges.expected is what Node prints; runs in a fresh directory.
import fs from "node:fs"
const p = "f.txt"
fs.writeFileSync(p, "0123456789abcdefghij")

const fd = fs.openSync(p, "r")
const b = Buffer.alloc(6)
console.log(fs.readSync(fd, b, 0, 6, 2), b.toString())
console.log(fs.readSync(fd, b, 0, 6, null), b.toString())
console.log(fs.readSync(fd, b), b.toString())
console.log(fs.readSync(fd, b, { position: 18 }), b.toString("utf8", 0, 2))
console.log(fs.readSync(fd, b, 0, 6, 100))
fs.closeSync(fd)
try { fs.readSync(fd, b) } catch (e) { console.log(e.code) }
try { fs.openSync("nope") } catch (e) { console.log(e.code) }

const h = await fs.promises.open(p)
const r = await h.read({ buffer: Buffer.alloc(4), position: 5, length: 3 })
console.log(r.bytesRead, r.buffer.toString("utf8", 0, 3), (await h.stat()).size)
const r2 = await h.read(Buffer.alloc(5), 0, 5, 15)
console.log(r2.bytesRead, r2.buffer.toString())
await h.close()

const collect = (s) => new Promise((res, rej) => { const ev = []; let d = ""; s.on("data", (c) => d += c.toString()); s.on("end", () => ev.push("end")); s.on("close", () => { ev.push("close"); res([d, ev.join()]) }); s.on("error", rej); })
console.log(await collect(fs.createReadStream(p, { start: 3, end: 8 })))
console.log(await collect(fs.createReadStream(p, { start: 3, end: 8, highWaterMark: 2 })))
console.log(await collect(fs.createReadStream(p)))
console.log(await collect(fs.createReadStream(p, { start: 15 })))
console.log(await collect(fs.createReadStream(p, { start: 30 })))
console.log(await collect(fs.createReadStream(p, { encoding: "utf8", highWaterMark: 7 })))
let n = 0; for await (const c of fs.createReadStream(p, { start: 1, end: 4, highWaterMark: 3 })) { n++; console.log(c.toString()) } console.log(n)
const e = fs.createReadStream("nope")
await new Promise((res) => { e.on("error", (er) => { console.log("err", er.code); }); e.on("close", res); })
const dd = fs.createReadStream(p, { highWaterMark: 4 }); let got = 0
await new Promise((res) => { dd.on("data", () => { got++; dd.destroy() }); dd.on("close", res) }); console.log(got, dd.destroyed)
