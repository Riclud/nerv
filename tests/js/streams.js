// ReadableStream without any IO: pulls, the queue, readers, cancelling and errors.
const show = (value) => console.log(JSON.stringify(value))

const failure = async (promise) => {
  try {
    await promise
  } catch (error) {
    return error
  }

  return "did not fail"
}

// A source is pulled only while the queue is below its high water mark or a read waits.
const log = []
let count = 0

const counted = new ReadableStream(
  {
    start: () => log.push("start"),
    pull(controller) {
      count += 1
      log.push(`pull ${count}`)
      controller.enqueue(count)

      if (count === 3) controller.close()
    },
  },
  { highWaterMark: 2 },
)

await null
await null
show([log, counted.locked])

const reader = counted.getReader()

show([await reader.read(), counted.locked])
show([await reader.read(), await reader.read(), await reader.read(), log])
await reader.closed
show("closed")

// One reader at a time, and a released lock lets the next one in.
const pair = ReadableStream.from(["a", "b"])
const one = pair.getReader()

show((await failure(Promise.resolve().then(() => pair.getReader()))).message)
show(await one.read())
one.releaseLock()
show([(await failure(one.read())).message, (await failure(one.closed)).message, pair.locked])

for await (const value of pair) show(value)

show(await pair.getReader().read())

// Leaving a `for await` early cancels the stream, unless preventCancel says no.
const cancels = []
const endless = () => {
  let next = 0

  return new ReadableStream({
    pull: (controller) => controller.enqueue(next++),
    cancel: (reason) => cancels.push(reason ?? "no reason"),
  })
}

for await (const value of endless()) {
  if (value === 2) break
}

const kept = endless()

for await (const value of kept.values({ preventCancel: true })) {
  if (value === 1) break
}

show([cancels, kept.locked, await kept.getReader().read()])
show(await endless().cancel("why"))
show(cancels)

// A read that waits gets the chunk enqueued later; the queue is skipped.
let push

const manual = new ReadableStream({ start: (controller) => (push = controller) })
const waiting = manual.getReader().read()

show(push.desiredSize)
push.enqueue("late")
show([await waiting, push.desiredSize])
push.close()
show([(await failure(Promise.resolve().then(() => push.enqueue("more")))).name, push.desiredSize])

// An error rejects what waits and every read after it.
const broken = new ReadableStream({ pull: () => Promise.reject(new Error("source broke")) })
const brokenReader = broken.getReader()

show([(await failure(brokenReader.read())).message, (await failure(brokenReader.closed)).message])
show((await failure(brokenReader.read())).message)

const thrower = new ReadableStream({
  start() {
    throw new Error("start threw")
  },
})

show((await failure(thrower.getReader().read())).message)

// Chunks can have sizes.
const sized = new ReadableStream(
  { start: (controller) => (push = controller) },
  { highWaterMark: 10, size: (chunk) => chunk.length },
)

push.enqueue("1234")
show(push.desiredSize)
show((await failure(Promise.resolve().then(() => push.enqueue({ length: -1 })))).name)
show((await failure(sized.getReader().read())).name)

show([
  String(new ReadableStream()),
  (await failure(Promise.resolve().then(() => new ReadableStream({ type: "nope" })))).name,
  (await failure(Promise.resolve().then(() => new ReadableStream().getReader({ mode: "byob" })))).name,
  (await failure(Promise.resolve().then(() => ReadableStream.from(5)))).name,
])

const locked = ReadableStream.from([1])

locked.getReader()
show((await failure(locked.cancel())).message)
