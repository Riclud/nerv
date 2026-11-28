// Node's Buffer: a Uint8Array with encodings. The common part: making one from text,
// bytes or other buffers, `toString` in utf8, hex, base64, base64url, latin1 and ascii,
// comparing, joining, and reading and writing numbers.

const ENCODINGS = ["utf8", "utf-8", "hex", "base64", "base64url", "latin1", "binary", "ascii", "ucs2", "ucs-2", "utf16le", "utf-16le"]

const BASE64 = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/"

const encoder = new TextEncoder()
const decoder = new TextDecoder()

const invalidEncoding = (encoding) => {
  return Object.assign(new TypeError(`Unknown encoding: ${encoding}`), { code: "ERR_UNKNOWN_ENCODING" })
}

const normalize = (encoding = "utf8") => {
  const name = String(encoding).toLowerCase()

  if (!ENCODINGS.includes(name)) throw invalidEncoding(encoding)

  if (name === "utf-8") return "utf8"

  if (name === "binary") return "latin1"

  if (name === "ucs2" || name === "ucs-2" || name === "utf-16le") return "utf16le"

  return name
}

const decodeBase64 = (text) => {
  // Node takes both alphabets, skips what is not in them and stops at padding.
  const clean = text.replace(/[-_]/g, (c) => (c === "-" ? "+" : "/")).replace(/[^A-Za-z0-9+/]/g, "")
  const bytes = new Uint8Array(Math.floor((clean.length * 3) / 4))

  let bits = 0
  let value = 0
  let length = 0

  for (const character of clean) {
    value = (value << 6) | BASE64.indexOf(character)
    bits += 6

    if (bits >= 8) {
      bits -= 8
      bytes[length++] = (value >> bits) & 0xff
    }
  }

  return bytes.subarray(0, length)
}

const encodeBase64 = (bytes, url) => {
  const alphabet = url ? BASE64.replace("+/", "-_") : BASE64

  let text = ""

  for (let index = 0; index < bytes.length; index += 3) {
    const [a, b = 0, c = 0] = [bytes[index], bytes[index + 1], bytes[index + 2]]
    const triple = (a << 16) | (b << 8) | c
    const left = bytes.length - index

    text += alphabet[(triple >> 18) & 63] + alphabet[(triple >> 12) & 63]
    text += left > 1 ? alphabet[(triple >> 6) & 63] : url ? "" : "="
    text += left > 2 ? alphabet[triple & 63] : url ? "" : "="
  }

  return text
}

const bytesOf = (text, encoding) => {
  switch (normalize(encoding)) {
    case "utf8":
      return encoder.encode(text)
    case "hex": {
      const pairs = text.match(/^(?:[0-9a-fA-F]{2})*/)[0]

      return Uint8Array.from({ length: pairs.length / 2 }, (_, index) => parseInt(pairs.slice(index * 2, index * 2 + 2), 16))
    }
    case "base64":
    case "base64url":
      return decodeBase64(text)
    case "latin1":
    case "ascii":
      return Uint8Array.from(text, (character) => character.charCodeAt(0) & 0xff)
    case "utf16le": {
      const bytes = new Uint8Array(text.length * 2)

      for (let index = 0; index < text.length; index++) {
        const code = text.charCodeAt(index)

        bytes[index * 2] = code & 0xff
        bytes[index * 2 + 1] = code >> 8
      }

      return bytes
    }
  }
}

// In pieces, so a big buffer does not pass more arguments than the engine takes.
const charCodes = (bytes) => {
  let text = ""

  for (let index = 0; index < bytes.length; index += 8192) {
    text += String.fromCharCode(...bytes.subarray(index, index + 8192))
  }

  return text
}

const textOf = (bytes, encoding) => {
  switch (normalize(encoding)) {
    case "utf8":
      return decoder.decode(bytes)
    case "hex":
      return Array.from(bytes, (byte) => byte.toString(16).padStart(2, "0")).join("")
    case "base64":
      return encodeBase64(bytes, false)
    case "base64url":
      return encodeBase64(bytes, true)
    case "latin1":
      return charCodes(bytes)
    case "ascii":
      return charCodes(Uint8Array.from(bytes, (byte) => byte & 0x7f))
    case "utf16le": {
      let text = ""

      for (let index = 0; index + 1 < bytes.length; index += 2) text += String.fromCharCode(bytes[index] | (bytes[index + 1] << 8))

      return text
    }
  }
}

// Numbers read and written through a DataView over the same bytes; Node's names map to it.
const NUMBERS = {
  UInt8: ["Uint8", 1],
  Int8: ["Int8", 1],
  UInt16: ["Uint16", 2],
  Int16: ["Int16", 2],
  UInt32: ["Uint32", 4],
  Int32: ["Int32", 4],
  Float: ["Float32", 4],
  Double: ["Float64", 8],
  BigUInt64: ["BigUint64", 8],
  BigInt64: ["BigInt64", 8],
}

export class Buffer extends Uint8Array {
  static from(value, encodingOrOffset = undefined, length = undefined) {
    if (typeof value === "string") return Buffer.#wrap(bytesOf(value, encodingOrOffset))

    if (value instanceof ArrayBuffer || value instanceof SharedArrayBuffer) {
      const offset = encodingOrOffset ?? 0

      return new Buffer(value, offset, length ?? value.byteLength - offset)
    }

    if (ArrayBuffer.isView(value) || Array.isArray(value)) return Buffer.#wrap(Uint8Array.from(value))

    if (value?.type === "Buffer" && Array.isArray(value.data)) return Buffer.#wrap(Uint8Array.from(value.data))

    throw Object.assign(new TypeError("The first argument must be a string, Buffer, ArrayBuffer, Array, or array-like object."), {
      code: "ERR_INVALID_ARG_TYPE",
    })
  }

  // Over the same memory, not a copy.
  static #wrap(bytes) {
    return new Buffer(bytes.buffer, bytes.byteOffset, bytes.byteLength)
  }

  static alloc(size, fill = 0, encoding = undefined) {
    const buffer = new Buffer(size)

    if (fill !== 0) buffer.fill(typeof fill === "string" ? Buffer.from(fill, encoding) : fill)

    return buffer
  }

  static allocUnsafe(size) {
    return new Buffer(size)
  }

  static allocUnsafeSlow(size) {
    return new Buffer(size)
  }

  static isBuffer(value) {
    return value instanceof Buffer
  }

  static isEncoding(encoding) {
    return typeof encoding === "string" && ENCODINGS.includes(encoding.toLowerCase())
  }

  static byteLength(value, encoding = "utf8") {
    if (typeof value !== "string") return value.byteLength

    return bytesOf(value, encoding).length
  }

  static concat(list, totalLength = undefined) {
    const length = totalLength ?? list.reduce((sum, item) => sum + item.length, 0)
    const joined = Buffer.alloc(length)

    let offset = 0

    for (const item of list) {
      if (offset >= length) break

      joined.set(item.subarray(0, length - offset), offset)
      offset += item.length
    }

    return joined
  }

  static compare(left, right) {
    return left.compare(right)
  }

  fill(value, offset = 0, end = this.length, encoding = undefined) {
    if (typeof offset === "string") return this.fill(value, 0, this.length, offset)

    if (typeof value === "number") return super.fill(value & 0xff, offset, end)

    const pattern = typeof value === "string" ? bytesOf(value, encoding) : value

    if (pattern.length === 0) return super.fill(0, offset, end)

    for (let index = offset; index < end; index++) this[index] = pattern[(index - offset) % pattern.length]

    return this
  }

  toString(encoding = "utf8", start = 0, end = this.length) {
    return textOf(this.subarray(start, end), encoding)
  }

  toJSON() {
    return { type: "Buffer", data: Array.from(this) }
  }

  equals(other) {
    return this.compare(other) === 0
  }

  compare(other, targetStart = 0, targetEnd = other.length, sourceStart = 0, sourceEnd = this.length) {
    const left = this.subarray(sourceStart, sourceEnd)
    const right = other.subarray(targetStart, targetEnd)

    for (let index = 0; index < Math.min(left.length, right.length); index++) {
      if (left[index] !== right[index]) return left[index] < right[index] ? -1 : 1
    }

    return Math.sign(left.length - right.length)
  }

  // A view of the same memory, as in Node (not a copy as on Uint8Array).
  slice(start = 0, end = this.length) {
    return this.subarray(start, end)
  }

  write(text, offset = 0, length = this.length - offset, encoding = "utf8") {
    if (typeof offset === "string") return this.write(text, 0, this.length, offset)

    const bytes = bytesOf(text, encoding).subarray(0, Math.min(length, this.length - offset))

    this.set(bytes, offset)

    return bytes.length
  }

  copy(target, targetStart = 0, sourceStart = 0, sourceEnd = this.length) {
    const bytes = this.subarray(sourceStart, Math.min(sourceEnd, sourceStart + target.length - targetStart))

    target.set(bytes, targetStart)

    return bytes.length
  }

  indexOf(value, offset = 0, encoding = undefined) {
    if (typeof value === "number") return super.indexOf(value & 0xff, offset)

    const needle = typeof value === "string" ? bytesOf(value, encoding) : value
    const start = offset < 0 ? Math.max(0, this.length + offset) : offset

    for (let index = start; index + needle.length <= this.length; index++) {
      if (needle.every((byte, at) => this[index + at] === byte)) return index
    }

    return -1
  }

  includes(value, offset = 0, encoding = undefined) {
    return this.indexOf(value, offset, encoding) !== -1
  }

  #view() {
    return new DataView(this.buffer, this.byteOffset, this.byteLength)
  }

  static {
    for (const [name, [type, size]] of Object.entries(NUMBERS)) {
      const ends = size === 1 ? [["", false]] : [["LE", true], ["BE", false]]

      for (const [end, little] of ends) {
        Object.defineProperty(Buffer.prototype, `read${name}${end}`, {
          value(offset = 0) {
            return this.#view()[`get${type}`](offset, little)
          },
          writable: true,
          configurable: true,
        })

        Object.defineProperty(Buffer.prototype, `write${name}${end}`, {
          value(value, offset = 0) {
            this.#view()[`set${type}`](offset, value, little)

            return offset + size
          },
          writable: true,
          configurable: true,
        })
      }
    }

    // Node's old lowercase names.
    for (const [old, name] of [["readUint8", "readUInt8"], ["writeUint8", "writeUInt8"]]) {
      Object.defineProperty(Buffer.prototype, old, { value: Buffer.prototype[name], writable: true, configurable: true })
    }
  }
}

export const kMaxLength = 2 ** 32

export const constants = { MAX_LENGTH: kMaxLength, MAX_STRING_LENGTH: 2 ** 29 - 24 }

export default { Buffer, kMaxLength, constants }
