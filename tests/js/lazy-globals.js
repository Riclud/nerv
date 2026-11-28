import { Response as Imported } from "nerv:fetch"

console.log(typeof fetch, typeof Headers, Imported === Response)
console.log(Object.keys(globalThis).includes("fetch"))

globalThis.fetch = "replaced"

console.log(fetch)
