// The smaller globals of Node; globals.expected is what Node 26 prints.
const show = (...values) => console.log(JSON.stringify(values))

show(global === globalThis, typeof setImmediate, typeof clearImmediate, typeof navigator.userAgent, navigator.hardwareConcurrency > 0)

const order = []

setImmediate((a, b) => order.push(`immediate ${a}${b}`), 1, 2)
clearImmediate(setImmediate(() => order.push("cleared")))
setTimeout(() => order.push("timeout"), 5)
await new Promise((resolve) => setTimeout(resolve, 20))
show(order)

const event = new CustomEvent("hello", { detail: { n: 1 } })

show(event instanceof Event, event.type, event.detail, new CustomEvent("x").detail, String(event))

const cycle = { name: "root", when: new Date(0), list: [1, "two", null, undefined], map: new Map([["k", { deep: true }]]), set: new Set([1, 2]) }

cycle.self = cycle

const bytes = new Uint8Array([1, 2, 3])
const copy = structuredClone({ cycle, bytes, view: bytes.subarray(1), re: /a+/gi, big: 10n, boxed: Object("s"), error: new RangeError("bad", { cause: "why" }) })

show(copy.cycle !== cycle, copy.cycle.self === copy.cycle, copy.cycle.when instanceof Date, copy.cycle.when.getTime(), copy.cycle.list, copy.cycle.list.length)
show([...copy.cycle.map], [...copy.cycle.set], copy.bytes !== bytes, [...copy.bytes], [...copy.view], copy.view.buffer === copy.bytes.buffer)
show(String(copy.re), copy.big === 10n, typeof copy.boxed, copy.error instanceof RangeError, copy.error.message, copy.error.cause)

for (const bad of [() => {}, Symbol("s"), { f() {} }, new (class Thing {})(), new WeakMap()]) {
  try {
    const cloned = structuredClone(bad)

    show("cloned", Object.getPrototypeOf(cloned) === Object.prototype)
  } catch (error) {
    show(error.name, error instanceof DOMException)
  }
}
