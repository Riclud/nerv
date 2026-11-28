import { serve } from "nerv:http"

// A body sent as a stream goes out as it is written, and a proxy passes a request's body on
// without reading it first.
const show = (value) => console.log(JSON.stringify(value))
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms))

const seen = []

const origin = serve({
  port: 0,
  async fetch(request) {
    const started = performance.now()
    const pieces = []

    for await (const piece of request.body) pieces.push([new TextDecoder().decode(piece), Math.round(performance.now() - started)])

    seen.push(pieces.map(([text]) => text).join(""))

    return Response.json({ method: request.method, first: pieces[0][0], firstBeforeEnd: pieces[0][1] < pieces.at(-1)[1], header: request.headers.get("x-through") })
  },
})

const slowly = new ReadableStream({
  async start(controller) {
    controller.enqueue(new TextEncoder().encode("first "))
    await sleep(100)
    controller.enqueue(new TextEncoder().encode("second"))
    controller.close()
  },
})

show(await (await fetch(origin.url, { method: "POST", body: slowly })).json())

const proxy = serve({
  port: 0,
  fetch(request) {
    const target = new URL(new URL(request.url).pathname, origin.url)

    return fetch(new Request(target, request), { headers: { "x-through": "proxy" } })
  },
})

const through = new ReadableStream({
  async start(controller) {
    controller.enqueue(new TextEncoder().encode("via "))
    await sleep(50)
    controller.enqueue(new TextEncoder().encode("proxy"))
    controller.close()
  },
})

show(await (await fetch(new URL("/x", proxy.url), { method: "PUT", body: through })).json())
show(seen)

// A body that fails stops the request.
const broken = new ReadableStream({
  start(controller) {
    controller.enqueue(new TextEncoder().encode("half"))
    controller.error(new Error("the source broke"))
  },
})

show(await fetch(origin.url, { method: "POST", body: broken }).then(() => "sent", (error) => [error.name, error.cause?.message]))

await origin.stop()
await proxy.stop()
