import { appendText, readBytes, readText, writeBytes, writeText } from "nerv:fs"

// Runs in an empty directory made by the test, so every path is relative.
const codeOf = async (promise) => {
  try {
    await promise
  } catch (error) {
    return error.code
  }

  return "no error"
}

await writeText("note.txt", "héllo, мир\n")
console.log(JSON.stringify(await readText("note.txt")))

await writeText("note.txt", "replaced")
console.log(await readText("note.txt"))

await appendText("log.txt", "one\n")
await appendText("log.txt", "two\n")
console.log(JSON.stringify(await readText("log.txt")))

const every = Uint8Array.from({ length: 256 }, (_, index) => index)

await writeBytes("every.bin", every)

const back = await readBytes("every.bin")

console.log(back instanceof Uint8Array, back.length, back.every((byte, index) => byte === index))

await writeBytes("empty.bin", new Uint8Array(0))
console.log((await readBytes("empty.bin")).length)

console.log(JSON.stringify(await readBytes("note.txt").then((bytes) => [...bytes.slice(0, 3)])))

await writeText({ toString: () => "coerced.txt" }, "path coerced")
console.log(await readText("coerced.txt"))

const missing = await readText("missing.txt").catch((error) => error)

console.log(missing.message)
console.log(await codeOf(readBytes("missing.txt")))
console.log(await codeOf(readText(".")))
console.log(await codeOf(writeText("no/such/dir/x.txt", "x")))
console.log(await codeOf(appendText("no/such/dir/x.txt", "x")))
console.log(await codeOf(writeText("note.txt/inside", "x")))
console.log(await codeOf(writeText(".", "x")))
console.log(await codeOf(readText("every.bin")))
console.log(await codeOf(writeText("bad.txt", 5)))
console.log(await codeOf(writeBytes("bad.bin", "text")))
console.log(await codeOf(appendText("bad.txt")))
