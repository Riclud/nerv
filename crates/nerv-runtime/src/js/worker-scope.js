import { cancellableOp, opSync } from "nerv:internal/ops"

// A worker's global scope: `self` is the global object, `postMessage` goes to the parent,
// and the parent's messages arrive as `message` events on `self` (with `onmessage`).

const events = new EventTarget()
const handlers = {}

globalThis.self = globalThis
globalThis.postMessage = (data) => opSync("worker.postToParent", data)
globalThis.addEventListener = (...args) => events.addEventListener(...args)
globalThis.removeEventListener = (...args) => events.removeEventListener(...args)
globalThis.dispatchEvent = (event) => events.dispatchEvent(event)

for (const type of ["message", "error"]) {
  Object.defineProperty(globalThis, `on${type}`, {
    get: () => handlers[type] ?? null,
    set: (handler) => {
      if (handlers[type]) events.removeEventListener(type, handlers[type])

      handlers[type] = typeof handler === "function" ? handler : null

      if (handlers[type]) events.addEventListener(type, handlers[type])
    },
    configurable: true,
  })
}

const inbox = opSync("worker.inbox")

let closed = false
let stopWaiting = null

// Stops taking the parent's messages; the worker ends once nothing else is left to do.
globalThis.close = () => {
  closed = true
  stopWaiting?.()
}

const receive = async () => {
  while (!closed) {
    const { promise, cancel } = cancellableOp("worker.receive", inbox)

    stopWaiting = cancel

    const data = await promise

    stopWaiting = null

    if (data === null) return

    events.dispatchEvent(new MessageEvent("message", { data }))
  }
}

void receive()
