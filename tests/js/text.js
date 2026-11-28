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

// Streaming decode: a character cut between pieces waits for the rest.
const cutBytes = new TextEncoder().encode("﻿é✓😀﻿")
const streamed = []

for (let size = 1; size <= 4; size++) {
  const decoder = new TextDecoder()

  let decodedText = ""

  for (let index = 0; index < cutBytes.length; index += size) decodedText += decoder.decode(cutBytes.subarray(index, index + size), { stream: true })

  streamed.push(decodedText + decoder.decode())
}

const unfinished = new TextDecoder()

console.log(JSON.stringify([...new Set(streamed)]), JSON.stringify(unfinished.decode(new Uint8Array([0xe2, 0x9c]), { stream: true }) + unfinished.decode()))
