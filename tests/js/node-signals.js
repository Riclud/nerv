// Signals sent to the program itself arrive as events; a listener does not keep it alive.
const seen = []

process.on("SIGTERM", (signal, number) => {
  seen.push([signal, number])
  console.log("got", signal, number)
})

process.once("SIGINT", (signal) => console.log("once", signal))

process.kill(process.pid, "SIGTERM")
await new Promise((resolve) => setTimeout(resolve, 100))
process.kill(process.pid, "SIGINT")
await new Promise((resolve) => setTimeout(resolve, 100))
process.kill(process.pid, "SIGTERM")
await new Promise((resolve) => setTimeout(resolve, 100))

console.log(seen.length, process.listenerCount("SIGINT"), process.listenerCount("SIGTERM"))
