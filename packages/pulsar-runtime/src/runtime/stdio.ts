import { FRAME_CONTROL, FRAME_DATA, MAX_FRAME, encodeDataFrame, encodeFrame, type Transport } from "./framing.ts"

/** Newline-delimited JSON over stdin/stdout. Bun and Node only. */
export const createStdioTransport = (): Transport => {
  let messageHandler: ((message: unknown) => void) | null = null
  let dataHandler: ((streamId: number, data: Uint8Array) => void) | null = null
  let closeHandler: (() => void) | null = null
  const parts: Buffer[] = []
  let buffered = 0
  let broken = false
  let started = false

  const send = (message: unknown): void => {
    const payload = Buffer.from(JSON.stringify(message), "utf8")

    process.stdout.write(encodeFrame(FRAME_CONTROL, payload))
  }

  const sendRaw = (text: string): void => {
    process.stdout.write(encodeFrame(FRAME_CONTROL, Buffer.from(text, "utf8")))
  }

  const sendBinary = (streamId: number, data: Uint8Array): void => {
    process.stdout.write(encodeDataFrame(streamId, data))
  }

  const receiveControl = (payload: Buffer) => {
    try {
      messageHandler?.(JSON.parse(payload.toString("utf8")))
    } catch {
      send({ jsonrpc: "2.0", id: null, error: { code: -32700, message: "parse error" } })
    }
  }

  const view = (): Buffer => {
    if (parts.length === 1) return parts[0]!

    const all = Buffer.concat(parts, buffered)

    parts.length = 0
    parts.push(all)

    return all
  }

  const skip = (count: number): void => {
    const rest = view().subarray(count)

    parts.length = 0
    parts.push(rest)
    buffered = rest.byteLength
  }

  const drain = (): void => {
    while (buffered >= 5) {
      const buf = view()
      const type = buf[0]!
      const length = buf.readUInt32LE(1)

      if (length > MAX_FRAME) {
        broken = true
        parts.length = 0
        buffered = 0
        closeHandler?.()

        return
      }

      if (buffered < 5 + length) return

      const payload = buf.subarray(5, 5 + length)

      skip(5 + length)

      if (type === FRAME_CONTROL) receiveControl(payload)
      else if (type === FRAME_DATA && payload.byteLength >= 4)
        dataHandler?.(payload.readUInt32LE(0), payload.subarray(4))
    }
  }

  const start = (): void => {
    if (started) return

    started = true

    process.stdin.on("data", (chunk: Buffer) => {
      if (broken) return

      parts.push(chunk)
      buffered += chunk.byteLength
      drain()
    })
    process.stdin.on("end", () => closeHandler?.())
    process.stdin.on("close", () => closeHandler?.())
    process.stdin.resume()
  }

  const close = (): void => {
    process.stdin.pause()
  }

  return {
    supportsBinary: true,
    send,
    sendRaw,
    sendBinary,
    onMessage: (handler) => {
      messageHandler = handler
    },
    onData: (handler) => {
      dataHandler = handler
    },
    onClose: (handler) => {
      closeHandler = handler
    },
    start,
    close,
  }
}
