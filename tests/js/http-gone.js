import { serve } from "nerv:http"

// request.signal aborts when the client goes away before the reply.
const show = (value) => console.log(JSON.stringify(value))

let heard

const noticed = new Promise((resolve) => (heard = resolve))

const server = serve({
  port: 0,
  fetch(request) {
    if (new URL(request.url).pathname === "/quick") return new Response(String(request.signal.aborted))

    // Waits until the client gives up.
    return new Promise((resolve) => {
      request.signal.addEventListener("abort", () => {
        heard([request.signal.reason.name, request.signal.reason.message])
        resolve(new Response("too late"))
      })
    })
  },
})

show(await (await fetch(new URL("/quick", server.url))).text())

const client = new AbortController()
const waiting = fetch(new URL("/slow", server.url), { signal: client.signal }).catch((error) => error.name)

setTimeout(() => client.abort(), 100)
show(await waiting)
show(await noticed)
await server.stop()
