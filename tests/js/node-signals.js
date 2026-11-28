// Signals sent to the program itself arrive as events; a listener does not keep it alive.
const seen = []

let arrived = null

const next = () => {
  return new Promise((resolve) => {
    // The timer keeps the program alive while the signal is on its way; a slow machine
    // gets the signal well before it fires.
    const timer = setTimeout(resolve, 5000)

    arrived = () => {
      clearTimeout(timer)
      resolve()
    }
  })
}

process.on("SIGTERM", (signal, number) => {
  seen.push([signal, number])
  console.log("got", signal, number)
  arrived?.()
})

process.once("SIGINT", (signal) => {
  console.log("once", signal)
  arrived?.()
})

for (const signal of ["SIGTERM", "SIGINT", "SIGTERM"]) {
  const waiting = next()

  process.kill(process.pid, signal)
  await waiting
}

console.log(seen.length, process.listenerCount("SIGINT"), process.listenerCount("SIGTERM"))
