import { readText } from "nerv:fs"

// The test serves on a local port and writes it to `port`. `/drip` sends "first", then
// holds the rest of its body until `/go` is asked for.
const base = `http://127.0.0.1:${(await readText("port")).trim()}`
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

// Aborting stops a body that is being read.
const controller = new AbortController()
const stopped = (await fetch(`${base}/drip`, { signal: controller.signal })).body.getReader()

show(decode((await stopped.read()).value))
controller.abort()
show((await failure(stopped.read())).name)

// The first piece is read while the server still holds back the rest.
const drip = await fetch(`${base}/drip`)
const reader = drip.body.getReader()

show([decode((await reader.read()).value), drip.bodyUsed, drip.body.locked])
show(await (await fetch(`${base}/go`)).text())

let rest = ""

for (;;) {
  const { value, done } = await reader.read()

  if (done) break

  rest += decode(value)
}

show(rest)

const pieces = []

for await (const piece of (await fetch(`${base}/text`)).body) pieces.push(decode(piece))

show(pieces.join(""))

const locked = await fetch(`${base}/text`)

locked.body.getReader()
show([(await failure(locked.text())).message, locked.bodyUsed])

const cancelled = await fetch(`${base}/text`)

await cancelled.body.cancel()
show([cancelled.bodyUsed, (await failure(cancelled.text())).name])

// A body read whole comes as one buffer.
const whole = await (await fetch(`${base}/bytes`)).bytes()

show([whole.length, whole.byteOffset, whole.buffer.byteLength])

// Built responses have bodies as streams too, and take a stream as their body.
show(decode((await new Response("built").body.getReader().read()).value))
show(new Response(null).body)

const streamed = new Response(ReadableStream.from([new Uint8Array([104, 105]), new Uint8Array([33])]))

show([await streamed.text(), streamed.bodyUsed])
show((await failure(Promise.resolve().then(() => new Response(5)))).message)
