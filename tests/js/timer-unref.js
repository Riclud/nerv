import { unrefTimer } from "nerv:internal/timers"

const unref = (id) => {
  unrefTimer(id)

  return id
}

// The loop stays alive for the 30 ms timer only, so the unref'd ones before it fire and
// the ones after it never do.
unref(setTimeout(() => console.log("unref'd, before the end"), 5))
setTimeout(() => console.log("kept"), 30)
unref(setTimeout(() => console.log("unref'd, after the end"), 200))

const ticks = []
const interval = unref(
  setInterval(() => {
    ticks.push("tick")

    if (ticks.length === 2) clearInterval(interval)
  }, 8),
)

// Unref'd twice, cleared, or already fired: all of them must leave the count right.
const twice = unref(setTimeout(() => {}, 1000))

unrefTimer(twice)
clearTimeout(unref(setTimeout(() => {}, 1000)))
unrefTimer(unref(setTimeout(() => {}, 0)))
unrefTimer(99999)
unrefTimer("nope")

setTimeout(() => console.log("ticks", ticks.length), 25)
