import { sha256, sha256File } from "nerv:hash"
import { args } from "nerv:process"

console.log(sha256(""))
console.log(sha256("abc"))
console.log(sha256("привет"))
console.log(sha256(new TextEncoder().encode("abc")))
console.log(sha256(new Uint8Array(0)) === sha256(""))

console.log(await sha256File(args[0]))
console.log(await sha256File(args[1]))

for (const path of [args[2], args[3]]) {
  try {
    await sha256File(path)
  } catch (error) {
    console.log(error.code)
  }
}

try {
  sha256(42)
} catch (error) {
  console.log(error.code ?? error.name)
}

try {
  sha256(new Uint16Array(2))
} catch (error) {
  console.log(error.code ?? error.name)
}

// An aborted hash rejects with the reason; one aborted before it starts never starts.
const stop = new AbortController()
const hashing = sha256File(args[0], { signal: stop.signal })

stop.abort(new Error("enough"))

try {
  await hashing
} catch (error) {
  console.log(error.message)
}

try {
  await sha256File(args[0], { signal: AbortSignal.abort() })
} catch (error) {
  console.log(error.name)
}

console.log(await sha256File(args[1], { signal: new AbortController().signal }))
