import { opSync } from "nerv:internal/ops"

// The Web Crypto part that needs no keys: random values and UUIDs. `subtle` is not here.

const QUOTA = 65536

const INTEGER_ARRAYS = [Int8Array, Uint8Array, Uint8ClampedArray, Int16Array, Uint16Array, Int32Array, Uint32Array, BigInt64Array, BigUint64Array]

export const getRandomValues = (array) => {
  if (!INTEGER_ARRAYS.some((Type) => array instanceof Type)) {
    throw new DOMException("The data argument must be an integer-type TypedArray", "TypeMismatchError")
  }

  if (array.byteLength > QUOTA) {
    throw new DOMException("The requested length exceeds 65,536 bytes", "QuotaExceededError")
  }

  if (array.byteLength === 0) return array

  new Uint8Array(array.buffer, array.byteOffset, array.byteLength).set(opSync("crypto.random", array.byteLength))

  return array
}

const hex = (bytes) => Array.from(bytes, (byte) => byte.toString(16).padStart(2, "0")).join("")

// Version 4: random, with the version and variant bits set.
export const randomUUID = () => {
  const bytes = opSync("crypto.random", 16)

  bytes[6] = (bytes[6] & 0x0f) | 0x40
  bytes[8] = (bytes[8] & 0x3f) | 0x80

  const text = hex(bytes)

  return `${text.slice(0, 8)}-${text.slice(8, 12)}-${text.slice(12, 16)}-${text.slice(16, 20)}-${text.slice(20)}`
}

export const crypto = { getRandomValues, randomUUID }
