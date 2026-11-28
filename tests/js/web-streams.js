// Writable and transform streams, piping and tee; web-streams.expected is what Node 26 prints.
const show = (value) => console.log(JSON.stringify(value))

const collect = () => {
  const chunks = []
  const log = []

  const stream = new WritableStream({
    start: () => log.push("start"),
    write: async (chunk) => {
      await null
      chunks.push(chunk)
    },
    close: () => log.push("close"),
    abort: (reason) => log.push(`abort ${reason}`),
  })

  return { stream, chunks, log }
}

// Writes go to the sink in order, one at a time; close waits for them.
const plain = collect()
const writer = plain.stream.getWriter()

show([plain.stream.locked, writer.desiredSize])
await Promise.all([writer.write("a"), writer.write("b"), writer.write("c")])
await writer.close()
show([plain.chunks, plain.log, await writer.closed])
show(await writer.write("late").catch((error) => error.name))

// A transform between a source and a sink.
const upper = new TransformStream({
  transform: (chunk, controller) => controller.enqueue(chunk.toUpperCase()),
  flush: (controller) => controller.enqueue("!"),
})
const piped = collect()

await ReadableStream.from(["x", "y", "z"]).pipeThrough(upper).pipeTo(piped.stream)
show([piped.chunks, piped.log])

// Text in pieces that cut characters, through the text streams.
const bytes = new TextEncoder().encode("héllo wörld ✓😀")
const pieces = []

for (let index = 0; index < bytes.length; index += 3) pieces.push(bytes.slice(index, index + 3))

const decoded = []

for await (const text of ReadableStream.from(pieces).pipeThrough(new TextDecoderStream())) decoded.push(text)

show(decoded.join(""))

const encoded = []

for await (const chunk of ReadableStream.from(["ab", "", "é"]).pipeThrough(new TextEncoderStream())) encoded.push([...chunk])

show(encoded)

// A failing source aborts the destination; a failing sink cancels the source.
const failing = new ReadableStream({
  start(controller) {
    controller.enqueue("ok")
    controller.error(new Error("source broke"))
  },
})
const victim = collect()

show(await failing.pipeTo(victim.stream).catch((error) => error.message))
show(victim.log)

const cancels = []
const endless = new ReadableStream({ pull: (controller) => controller.enqueue(1), cancel: (reason) => cancels.push(String(reason)) })
const breaking = new WritableStream({ write: () => Promise.reject(new Error("sink broke")) })

show(await endless.pipeTo(breaking).catch((error) => error.message))
show(cancels)

// An abort signal stops a pipe.
const controller = new AbortController()
const slow = new ReadableStream({
  pull: (stream) => {
    return new Promise((resolve) => {
      setTimeout(() => {
        // The pipe may have cancelled the stream meanwhile; then there is nowhere to put it.
        try {
          stream.enqueue(1)
        } catch {}

        resolve()
      }, 5)
    })
  },
})
const stopping = slow.pipeTo(new WritableStream(), { signal: controller.signal })

setTimeout(() => controller.abort(new Error("enough")), 20)
show(await stopping.catch((error) => error.message))

// tee gives every chunk to both branches.
const [left, right] = ReadableStream.from([1, 2, 3]).tee()
const both = await Promise.all([left, right].map(async (branch) => {
  const seen = []

  for await (const value of branch) seen.push(value)

  return seen
}))

show(both)

// Backpressure: ready waits while the queue is full.
let release
const gate = new Promise((resolve) => (release = resolve))
const held = new WritableStream({ write: () => gate }, new CountQueuingStrategy({ highWaterMark: 2 }))
const heldWriter = held.getWriter()

void heldWriter.write(1)
void heldWriter.write(2)
void heldWriter.write(3)
show(heldWriter.desiredSize)

let ready = false

void heldWriter.ready.then(() => (ready = true))
await null
show(ready)
release()
await heldWriter.close()
show([ready, new ByteLengthQueuingStrategy({ highWaterMark: 8 }).size(new Uint8Array(5))])

const aborted = collect()

await aborted.stream.abort("why")
show(aborted.log)
