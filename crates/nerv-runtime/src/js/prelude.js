import { Headers, Response, fetch } from "nerv:fetch"

const install = (name, value) => {
  Object.defineProperty(globalThis, name, {
    value,
    writable: true,
    configurable: true,
    enumerable: false,
  })
}

install("fetch", fetch)
install("Headers", Headers)
install("Response", Response)
