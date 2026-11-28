import { serve } from "nerv:http"

// A server and its client in one script: what the handler sees, how replies go out, and
// that a stopped server lets the program end.
const show = (value) => console.log(JSON.stringify(value))
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms))

const server = await serve({
  port: 0,
  async fetch(request) {
    const url = new URL(request.url)

    switch (url.pathname) {
      case "/echo":
        return Response.json({
          method: request.method,
          body: await request.text(),
          q: url.searchParams.getAll("q"),
          mine: request.headers.get("x-mine"),
          type: request.headers.get("content-type"),
        })
      case "/pieces": {
        const sizes = []

        for await (const piece of request.body) sizes.push(piece.length)

        return new Response(String(sizes.reduce((sum, size) => sum + size, 0)))
      }
      case "/stream":
        return new Response(ReadableStream.from(["one ", "two ", "three"].map((text) => new TextEncoder().encode(text))), {
          headers: { "x-kind": "streamed" },
        })
      case "/slow":
        await sleep(300)

        return new Response("slow")
      case "/moved":
        return Response.redirect(new URL("/plain", url), 307)
      case "/missing":
        return new Response("no such page", { status: 404, headers: { "content-type": "text/plain" } })
      case "/throws":
        throw new Error("the handler broke")
      case "/wrong":
        return "not a response"
      default:
        return new Response(`plain ${request.method} ${url.pathname}`)
    }
  },
})

const at = (path) => new URL(path, server.url)

show([server.hostname, server.port > 0, server.url.href === `http://127.0.0.1:${server.port}/`])

const plain = await fetch(at("/"))

show([plain.status, plain.headers.get("content-type"), await plain.text()])

const echo = await fetch(at("/echo?q=1&q=2"), { method: "POST", headers: { "x-mine": "yes" }, body: "the body" })

show(await echo.json())

const request = new Request(at("/echo"), { method: "put", body: new Uint8Array([104, 105]), headers: [["x-mine", "from a Request"]] })

show([request.method, request.url === at("/echo").href, request.bodyUsed])
show(await (await fetch(request)).json())

const big = new Uint8Array(3 * 1024 * 1024).fill(7)

show(await (await fetch(at("/pieces"), { method: "POST", body: big })).text())

const streamed = await fetch(at("/stream"))

show([streamed.headers.get("x-kind"), streamed.headers.get("transfer-encoding"), await streamed.text()])

const moved = await fetch(at("/moved"))

show([moved.status, moved.url === at("/plain").href, await moved.text()])

const missing = await fetch(at("/missing"))

show([missing.status, missing.ok, await missing.text()])

const failed = await Promise.all([fetch(at("/throws")), fetch(at("/wrong"))])

show(await Promise.all(failed.map(async (response) => [response.status, await response.text()])))

// Requests are handled at the same time: three slow ones take about as long as one, well
// under the 900 ms they would take one after another.
const started = performance.now()
const slow = await Promise.all([fetch(at("/slow")), fetch(at("/slow")), fetch(at("/slow"))])

show([await Promise.all(slow.map((response) => response.text())), performance.now() - started < 800])

await server.stop()

try {
  await fetch(at("/"))
} catch (error) {
  show([error.message, error.cause.code])
}

// A signal stops a server too, and an error handler answers for a failing one.
const controller = new AbortController()
const second = await serve({
  port: 0,
  signal: controller.signal,
  fetch: () => {
    throw new Error("always")
  },
  onError: (error) => new Response(`handled: ${error.message}`, { status: 503 }),
})

const handled = await fetch(second.url)

show([handled.status, await handled.text()])
controller.abort()
await second.finished
show("both stopped")
