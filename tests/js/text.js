const bytes = new TextEncoder().encode("привет, nerv")

console.log(bytes.constructor.name, bytes.length)
console.log(new TextDecoder().decode(bytes))
console.log(new TextDecoder().decode(new Uint8Array([0xef, 0xbb, 0xbf, 0x41])))
console.log(new TextDecoder("utf-8", { ignoreBOM: true }).decode(new Uint8Array([0xef, 0xbb, 0xbf, 0x41])).length)
console.log(new TextDecoder().decode(new Uint8Array([0x41, 0xff, 0x42])))
console.log(new TextDecoder().decode(bytes.buffer).length, new TextDecoder().decode())

try {
  new TextDecoder("utf-8", { fatal: true }).decode(new Uint8Array([0xff]))
} catch (error) {
  console.log(error.name, error.message)
}

try {
  new TextDecoder("latin1")
} catch (error) {
  console.log(error.name)
}
