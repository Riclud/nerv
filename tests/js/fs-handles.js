import { create, open, readStream, readText } from "nerv:fs"

// Runs in a fresh directory. Files opened, read and written a piece at a time.
const show = (value) => console.log(JSON.stringify(value))
const decode = (bytes) => new TextDecoder().decode(bytes)

const failure = async (promise) => {
  try {
    await promise
  } catch (error) {
    return error
  }

  return "did not fail"
}

const out = await create("notes.txt")

await out.write("one ")
await out.write(new TextEncoder().encode("two"))
await out.close()
await out.close()
show(await readText("notes.txt"))

const file = await open("notes.txt")

show([decode(await file.read(4)), decode(await file.read()), await file.read()])
await file.close()
show((await failure(file.read())).code)

const log = await open("notes.txt", { read: false, append: true })

await log.write(" three")
await log.close()
show(await readText("notes.txt"))

show((await failure(open("missing.txt"))).code)
show((await failure(open("notes.txt", { write: true, createNew: true }))).code)
show((await failure(open("notes.txt").then((handle) => handle.write(5)))).name)
show((await failure(open("notes.txt").then((handle) => handle.read(0)))).code)

// A big file comes in pieces of 64 KiB; the whole of it in one.
const big = await create("big.bin")
const block = new Uint8Array(100_000).map((_, index) => index % 251)

await big.write(block)
await big.close()

const sizes = []

for await (const piece of readStream("big.bin")) sizes.push(piece.length)

show(sizes)

{
  await using whole = await open("big.bin")

  const bytes = await whole.readAll()

  show([bytes.length, bytes[99_999] === 99_999 % 251])
}

// A stream that is cancelled closes its file.
const handle = await open("big.bin")
const reader = handle.readable.getReader()

show((await reader.read()).value.length)
await reader.cancel()
show((await failure(handle.read())).code)
show((await failure(Promise.resolve().then(() => new handle.constructor()))).message)
