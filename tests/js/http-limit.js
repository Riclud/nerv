// A server with a small body limit; the test talks to it over raw TCP, so it can send a
// chunked body that says nothing of its size.
import { serve } from "nerv:http"

const server = serve({
  port: 0,
  maxRequestBodySize: 10,
  async fetch(request, server) {
    const peer = server.requestIP(request)

    try {
      const text = await request.text()

      return new Response(`read ${text.length} from ${peer.family}`)
    } catch (error) {
      return new Response(`refused: ${error.cause?.code ?? error.code}`, { status: 413 })
    }
  },
})

console.log(server.port)

// The test ends the program once it has asked its questions.
await server.finished
