// process.stdin in Node's event style: pieces as Buffers, held back while paused.
let size = 0
let buffers = true
let paused = false

process.stdin.on("data", (piece) => {
  if (paused) throw new Error("a piece came while paused")

  size += piece.length
  buffers &&= Buffer.isBuffer(piece)

  paused = true
  process.stdin.pause()
  setTimeout(() => {
    paused = false
    process.stdin.resume()
  }, 1)
})

process.stdin.on("end", () => console.log(size, buffers))
