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

    // Streaming ({ stream: true }) is not supported yet: every call decodes a whole text.
    decode(input = undefined) {
      return decodeUTF8(bytesOf(input), this.#fatal, this.#ignoreBOM)
    }
  }

  for (const [name, value] of [["TextEncoder", TextEncoder], ["TextDecoder", TextDecoder]]) {
    Object.defineProperty(globalThis, name, { value, writable: true, configurable: true, enumerable: false })
  }
}
