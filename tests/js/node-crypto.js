// Node's crypto as nerv copies it; node-crypto.expected is what Node 26 prints. Random
// values are only checked for shape.
import nodeCrypto, { createHash, createHmac, hash, randomBytes, randomInt, randomUUID, timingSafeEqual } from "node:crypto"

const show = (...values) => console.log(JSON.stringify(values))

show(createHash("sha256").update("abc").digest("hex"), createHash("SHA1").update("abc").digest("base64"))
show(createHash("sha512").update("a").update(Buffer.from("bc")).digest("hex").slice(0, 32), createHash("sha384").digest("hex").slice(0, 16))
show(createHmac("sha256", "key").update("The quick brown fox jumps over the lazy dog").digest("hex"))
show(hash("sha1", "abc"), hash("sha256", "abc", "base64"), Buffer.isBuffer(createHash("sha256").update("x").digest()))

const done = createHash("sha256")

done.digest()

try {
  done.update("again")
} catch (error) {
  show(error.code)
}

try {
  createHash("whirlpool")
} catch (error) {
  show(error.code)
}

const uuid = randomUUID()

show(/^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/.test(uuid), uuid === randomUUID())
show(randomBytes(16).length, Buffer.isBuffer(randomBytes(4)), randomBytes(32).equals(randomBytes(32)))

const ints = Array.from({ length: 200 }, () => randomInt(3, 6))

show(ints.every((n) => n >= 3 && n < 6), new Set(ints).size, randomInt(1) === 0)
show(timingSafeEqual(Buffer.from("abc"), Buffer.from("abc")), timingSafeEqual(Buffer.from("abc"), Buffer.from("abd")))

const filled = crypto.getRandomValues(new Uint32Array(8))

show(filled.length, filled.some((n) => n !== 0), typeof crypto.randomUUID(), nodeCrypto.webcrypto.getRandomValues === crypto.getRandomValues)

for (const wrong of [new Uint8Array(65537), new Float32Array(2)]) {
  try {
    crypto.getRandomValues(wrong)
  } catch (error) {
    show(error.name, error instanceof DOMException)
  }
}
