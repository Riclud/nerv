import { stdin } from "nerv:process"

// What came on standard input, read in pieces as it arrives.
let size = 0
let text = ""

for await (const piece of stdin) {
  size += piece.length
  text += new TextDecoder().decode(piece, { stream: true })
}

console.log(size, JSON.stringify(text.slice(0, 12)), text.endsWith("end"))
