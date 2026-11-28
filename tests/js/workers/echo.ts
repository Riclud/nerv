// A worker that answers each message, and reports that it started.
postMessage({ ready: true, self: self === globalThis })

self.onmessage = (event: MessageEvent) => {
  const { n, text, bytes } = event.data

  if (n === -1) throw new Error("asked to fail")

  postMessage({ doubled: n * 2, upper: String(text).toUpperCase(), sum: bytes ? [...bytes].reduce((a: number, b: number) => a + b, 0) : 0 })
}
