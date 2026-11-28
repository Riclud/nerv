// Prints the same in Node 26 and nerv, apart from the stack frames of errors, which it leaves out.
const show = (...values) => console.log(...values)

const failure = (run) => {
  try {
    run()
  } catch (error) {
    return [error.name, error.code, error.message]
  }

  return "did not throw"
}

const controller = new AbortController()
const { signal } = controller
const seen = []

show(controller, signal, Object.prototype.toString.call(signal))
show(signal.aborted, signal.reason, signal.onabort)
signal.throwIfAborted()

signal.addEventListener("abort", (event) => {
  seen.push(["listener", event.type, event.target === signal, event.isTrusted, event instanceof Event])
})
signal.onabort = (event) => seen.push(["onabort", event.type, event.target === signal])
signal.addEventListener("abort", () => seen.push(["once"]), { once: true })

controller.abort()
controller.abort("ignored")
show(seen)
show(signal.aborted, signal.reason.name, signal.reason.message, signal.reason.code)
show(signal.reason instanceof DOMException, signal.reason instanceof Error, signal.reason.constructor === DOMException)
show(failure(() => signal.throwIfAborted()))

const reasoned = new AbortController()

reasoned.abort("because")
show(reasoned.signal.reason, failure(() => reasoned.signal.throwIfAborted()))

const object = new AbortController()
const why = new Error("custom")

object.abort(why)
show(object.signal.reason === why)

show(AbortSignal.abort().aborted, AbortSignal.abort(5).reason, AbortSignal.abort().reason.name)
show(failure(() => new AbortSignal()))
show(failure(() => AbortSignal.timeout("a")), failure(() => AbortSignal.timeout(-1)))
show(failure(() => AbortSignal.timeout(1.5)))

// any: the first source to abort wins, and a signal that is already aborted settles it at once.
const first = new AbortController()
const second = new AbortController()
const either = AbortSignal.any([first.signal, second.signal])
const events = []

either.addEventListener("abort", () => events.push(either.reason))
show(either.aborted)
second.abort("second")
first.abort("first")
show(either.aborted, either.reason, events)
show(AbortSignal.any([new AbortController().signal, AbortSignal.abort("early")]).reason)
show(AbortSignal.any([]).aborted)
show(failure(() => AbortSignal.any(5)), failure(() => AbortSignal.any([5])))

// The timer of a timeout does not keep the program alive; this one is held open by another.
const timed = AbortSignal.timeout(10)

timed.addEventListener("abort", () => {
  show("timeout", timed.reason.name, timed.reason.code, timed.reason.message)
})
show(timed.aborted)
await new Promise((resolve) => setTimeout(resolve, 40))
show(timed.aborted)

// Listeners: handleEvent objects, duplicates, removal, listeners added during a dispatch.
const target = new EventTarget()
const order = []
const handler = () => order.push("handler")

target.addEventListener("x", handler)
target.addEventListener("x", handler)
target.addEventListener("x", { handleEvent: (event) => order.push(`object ${event.type}`) })
target.addEventListener("x", () => {
  order.push("adds")
  target.addEventListener("x", () => order.push("late"))
})
show(target.dispatchEvent(new Event("x")), order)
order.length = 0
target.removeEventListener("x", handler)
target.dispatchEvent(new Event("x"))
show(order.slice(0, 2))

const cancelable = new Event("c", { cancelable: true })

target.addEventListener("c", (event) => event.preventDefault())
show(target.dispatchEvent(cancelable), cancelable.defaultPrevented, new Event("c").defaultPrevented)

const stopping = new EventTarget()
const stopped = []

stopping.addEventListener("s", (event) => {
  stopped.push(1)
  event.stopImmediatePropagation()
})
stopping.addEventListener("s", () => stopped.push(2))
stopping.dispatchEvent(new Event("s"))
show(stopped)

const gate = new AbortController()
const gated = []

target.addEventListener("g", () => gated.push("g"), { signal: gate.signal })
target.dispatchEvent(new Event("g"))
gate.abort()
target.dispatchEvent(new Event("g"))
show(gated)

show(failure(() => target.dispatchEvent({ type: "x" })))
show(failure(() => new Event()))
show(new Event("kind").type, new Event("kind").target, new Event("kind").bubbles)

// DOMException
const exception = new DOMException("boom", "NotFoundError")

show(exception.name, exception.code, String(exception), Object.prototype.toString.call(exception))
show(new DOMException().name, new DOMException("m").name, new DOMException("m", { name: "AbortError" }).code)
show(DOMException.ABORT_ERR, DOMException.TIMEOUT_ERR, new DOMException("x", "Custom").code)
show(new DOMException("c", { name: "AbortError", cause: why }).cause === why)

// Signals made with any() from a long-lived source do not pile up on it once they are gone.
const longLived = new AbortController()
let attached = 0

const realAdd = longLived.signal.addEventListener.bind(longLived.signal)
const realRemove = longLived.signal.removeEventListener.bind(longLived.signal)

longLived.signal.addEventListener = (...args) => {
  attached += 1
  realAdd(...args)
}
longLived.signal.removeEventListener = (...args) => {
  attached -= 1
  realRemove(...args)
}

const makeMany = () => {
  for (let index = 0; index < 1000; index++) AbortSignal.any([longLived.signal, new AbortController().signal])
}

makeMany()
await new Promise((resolve) => setTimeout(resolve, 10))
console.log(attached < 1000)
