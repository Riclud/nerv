// Bun.file(...).slice: a range of a file, read only when asked. bun-file-slice.expected is
// what Bun 1.3 prints; runs in a fresh directory.
await Bun.write("f.txt", "0123456789")

const file = Bun.file("f.txt")
const show = async (part) => console.log(part.size, JSON.stringify(part.type), part.name, JSON.stringify(await part.text()))

// Bun counts a negative index from the end only once the size is known.
await file.exists()

await show(file.slice(2, 5))
await show(file.slice(-3))
await show(file.slice(2, -2))
await show(file.slice(5, 2))
await show(file.slice(20))
await show(file.slice(-20, 3))
await show(file.slice(2, 8).slice(1, 3))
await show(file.slice(2, 8).slice(-2))
await show(file.slice(1, 4, "x/y"))
await show(file.slice())
await show(file.slice(undefined, 4))

console.log([...(await file.slice(1, 3).bytes())], new Uint8Array(await file.slice(1, 3).arrayBuffer()).length)

const response = new Response(file.slice(2, 5))

console.log(JSON.stringify([...response.headers]), await response.text())
console.log(JSON.stringify([...new Response(file.slice(2, 5, "a/b")).headers]))

const chunks = []

for await (const chunk of file.slice(4, 9).stream()) chunks.push(new TextDecoder().decode(chunk))

console.log(chunks.join(""))

// A big file is read only in the range, and sent with the length that was asked for.
await Bun.write("big.bin", new Uint8Array(40 * 1024 * 1024).fill(7))

const big = Bun.file("big.bin")
const server = Bun.serve({
  port: 0,
  fetch: () => new Response(big.slice(1000, 70000), { status: 206, headers: { "content-length": "69000" } }),
})
const got = await fetch(`http://127.0.0.1:${server.port}/`)
const body = await got.bytes()

console.log(got.status, got.headers.get("content-length"), body.length, body[0], body.at(-1))
server.stop()
