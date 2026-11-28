const order = []
const log = (step) => order.push(step)

setTimeout(() => log("timeout 80"), 80)
setTimeout(() => log("timeout 0"), 0)
setTimeout((a, b) => log(`args ${a} ${b}`), 50, "x", "y")
Promise.resolve().then(() => log("microtask"))
queueMicrotask(() => log("queueMicrotask"))

const cancelled = setTimeout(() => log("never"), 10)
clearTimeout(cancelled)

let ticks = 0
const interval = setInterval(() => {
  ticks += 1
  log(`interval ${ticks}`)

  if (ticks === 3) clearInterval(interval)
}, 1)

setTimeout(() => {
  setTimeout(() => {
    log("nested")
    console.log(order.join("\n"))
  }, 0)
}, 120)

log("sync")
