import { crypto as webcrypto, getRandomValues, randomUUID } from "nerv:internal/crypto"
import { opSync } from "nerv:internal/ops"
import { Buffer } from "node:buffer"

// Node's crypto, the common part: random bytes and numbers, UUIDs, hashes and HMACs over
// ring (sha1, sha256, sha384, sha512; no md5), and a timing-safe compare.

const bytesOf = (data, encoding = "utf8") => {
  if (typeof data === "string") return Buffer.from(data, encoding)

  if (ArrayBuffer.isView(data)) return new Uint8Array(data.buffer, data.byteOffset, data.byteLength)

  throw Object.assign(new TypeError('The "data" argument must be of type string or an instance of Buffer, TypedArray, or DataView'), {
    code: "ERR_INVALID_ARG_TYPE",
  })
}

// A hash in progress lives in the runtime; one dropped unfinished is let go there too.
const unfinished = new FinalizationRegistry((id) => opSync("crypto.hashDrop", id))

class Digest {
  #id

  constructor(id) {
    this.#id = id
    unfinished.register(this, id, this)
  }

  update(data, encoding = undefined) {
    opSync("crypto.hashUpdate", this.#id, bytesOf(data, encoding))

    return this
  }

  digest(encoding = undefined) {
    unfinished.unregister(this)

    const bytes = opSync("crypto.hashFinish", this.#id)
    const buffer = Buffer.from(bytes.buffer, bytes.byteOffset, bytes.byteLength)

    return encoding ? buffer.toString(encoding) : buffer
  }
}

export class Hash extends Digest {}

export class Hmac extends Digest {}

export const createHash = (algorithm) => new Hash(opSync("crypto.hashStart", String(algorithm)))

export const createHmac = (algorithm, key) => new Hmac(opSync("crypto.hmacStart", String(algorithm), bytesOf(key)))

/** Node 21's one-shot hash: hex unless another encoding is asked for. */
export const hash = (algorithm, data, encoding = "hex") => {
  const digest = createHash(algorithm).update(data)

  return encoding === "buffer" ? digest.digest() : digest.digest(encoding)
}

export const getHashes = () => ["sha1", "sha256", "sha384", "sha512"]

export const randomBytes = (size, callback = undefined) => {
  const bytes = opSync("crypto.random", size)
  const buffer = Buffer.from(bytes.buffer, bytes.byteOffset, bytes.byteLength)

  if (!callback) return buffer

  queueMicrotask(() => callback(null, buffer))
}

export const randomFillSync = (target, offset = 0, size = target.byteLength - offset) => {
  new Uint8Array(target.buffer ?? target, (target.byteOffset ?? 0) + offset, size).set(opSync("crypto.random", size))

  return target
}

// Uniform in [min, max): values from the top of the range that would favour some
// results are drawn again.
export const randomInt = (min, max = undefined, callback = undefined) => {
  const [low, high] = max === undefined || typeof max === "function" ? [0, min] : [min, max]
  const done = typeof max === "function" ? max : callback
  const range = high - low

  if (!Number.isSafeInteger(low) || !Number.isSafeInteger(high) || range <= 0 || range > 2 ** 48) {
    throw Object.assign(new RangeError(`The value of "max" is out of range. It must be greater than "min" (${low}) and at most 2^48 above it`), {
      code: "ERR_OUT_OF_RANGE",
    })
  }

  const limit = 2 ** 48 - (2 ** 48 % range)

  let value

  do {
    const bytes = opSync("crypto.random", 6)

    value = bytes.reduce((sum, byte) => sum * 256 + byte, 0)
  } while (value >= limit)

  const result = low + (value % range)

  if (!done) return result

  queueMicrotask(() => done(null, result))
}

export const timingSafeEqual = (left, right) => {
  if (left.byteLength !== right.byteLength) {
    throw Object.assign(new RangeError("Input buffers must have the same byte length"), { code: "ERR_CRYPTO_TIMING_SAFE_EQUAL_LENGTH" })
  }

  const a = bytesOf(left)
  const b = bytesOf(right)

  let difference = 0

  for (let index = 0; index < a.length; index++) difference |= a[index] ^ b[index]

  return difference === 0
}

export { getRandomValues, randomUUID, webcrypto }

export default {
  createHash,
  createHmac,
  hash,
  getHashes,
  randomBytes,
  randomFillSync,
  randomInt,
  randomUUID,
  getRandomValues,
  timingSafeEqual,
  webcrypto,
  Hash,
  Hmac,
}
