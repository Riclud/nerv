// What only nerv has: a position for FileHandle.read, readStream with a range, and what
// Bun.write does with a slice (Bun copies the whole file there).
import * as fs from "nerv:fs"

await fs.writeText("p.txt", "0123456789")

const file = await fs.open("p.txt")
const text = (bytes) => (bytes === null ? null : new TextDecoder().decode(bytes))

console.log(JSON.stringify([text(await file.read(3)), text(await file.read(3, 7)), text(await file.read(3)), text(await file.read(3, 10)), text(await file.read(3, 50))]))
await file.close()

const parts = []

for await (const chunk of fs.readStream("p.txt", { start: 2, end: 9 })) parts.push(text(chunk))

console.log(JSON.stringify(parts))
console.log(text(await fs.readRange("p.txt", 4, 8)), (await fs.readRange("p.txt", 8, 100)).length, (await fs.readAt("p.txt", 0, 0)).length)

await Bun.write("copy.txt", Bun.file("p.txt").slice(3, 6))
console.log(await fs.readText("copy.txt"))
