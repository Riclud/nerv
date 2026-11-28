// TextEncoder and TextDecoder for UTF-8, the only encoding the standard requires; the
// bytes work is done by the two native functions passed in.
;(encodeUTF8, decodeUTF8) => {
  const LABELS = new Set(["utf-8", "utf8", "unicode-1-1-utf-8"])

  const bytesOf = (input) => {
    if (input === undefined) return new Uint8Array(0)

    if (input instanceof Uint8Array) return input

    if (input instanceof ArrayBuffer) return new Uint8Array(input)

    if (ArrayBuffer.isView(input)) return new Uint8Array(input.buffer, input.byteOffset, input.byteLength)

    throw new TypeError("decode takes an ArrayBuffer or a view of one")
  }

  // Where a character that the bytes end inside of begins; the length when none is cut.
  const incompleteTail = (bytes) => {
    for (let back = 1; back <= Math.min(3, bytes.length); back++) {
      const byte = bytes[bytes.length - back]

      if ((byte & 0xc0) === 0x80) continue

      const size = byte >= 0xf0 ? 4 : byte >= 0xe0 ? 3 : byte >= 0xc0 ? 2 : 1

      return size > back ? bytes.length - back : bytes.length
    }

    return bytes.length
  }

  class TextEncoder {
    get encoding() {
      return "utf-8"
    }

    encode(input = "") {
      return encodeUTF8(String(input))
    }
  }

  class TextDecoder {
    #fatal
    #ignoreBOM
    // The start of a character cut at the end of the last streamed piece.
    #pending = new Uint8Array(0)
    // A BOM counts only at the start of a stream.
    #started = false

    constructor(label = "utf-8", options = {}) {
      const name = String(label).trim().toLowerCase()

      if (!LABELS.has(name)) throw new RangeError(`the encoding ${label} is not supported`)

      this.#fatal = Boolean(options.fatal)
      this.#ignoreBOM = Boolean(options.ignoreBOM)
    }

    get encoding() {
      return "utf-8"
    }

    get fatal() {
      return this.#fatal
    }

    get ignoreBOM() {
      return this.#ignoreBOM
    }

    // With { stream: true } a character cut at the end waits for the rest in the next call;
    // a call without it ends the stream.
    decode(input = undefined, options = {}) {
      const stream = Boolean(options?.stream)
      const given = bytesOf(input)

      let bytes = given

      if (this.#pending.length > 0) {
        bytes = new Uint8Array(this.#pending.length + given.length)
        bytes.set(this.#pending)
        bytes.set(given, this.#pending.length)
      }

      const cut = stream ? incompleteTail(bytes) : bytes.length

      this.#pending = bytes.slice(cut)

      const text = decodeUTF8(bytes.subarray(0, cut), this.#fatal, this.#ignoreBOM || this.#started)

      this.#started = stream && (this.#started || cut > 0)

      return text
    }
  }

  for (const [name, value] of [["TextEncoder", TextEncoder], ["TextDecoder", TextDecoder]]) {
    Object.defineProperty(globalThis, name, { value, writable: true, configurable: true, enumerable: false })
  }
}
