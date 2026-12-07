import { lazyGlobals } from "nerv:internal/globals"
import { importSync } from "nerv:internal/script"

// The UI diff runs in Rust; an app's SDK finds it at globalThis.__nervUi.
import "nerv:ui"

// fetch is compiled on first use, so a script without network pays nothing for it.
lazyGlobals("nerv:internal/fetch", ["fetch", "Headers", "Request", "Response"])

lazyGlobals("nerv:internal/performance", ["performance"])

// Events and cancelling are compiled together on the first use of any of them.
lazyGlobals("nerv:internal/web", [
  "AbortController",
  "AbortSignal",
  "CustomEvent",
  "DOMException",
  "ErrorEvent",
  "MessageEvent",
  "Event",
  "EventTarget",
])

lazyGlobals("nerv:internal/streams", [
  "ByteLengthQueuingStrategy",
  "CountQueuingStrategy",
  "ReadableStream",
  "ReadableStreamDefaultController",
  "ReadableStreamDefaultReader",
  "TextDecoderStream",
  "TextEncoderStream",
  "TransformStream",
  "TransformStreamDefaultController",
  "WritableStream",
  "WritableStreamDefaultController",
  "WritableStreamDefaultWriter",
])

// Node's `process`, for packages written for Node; scripts import nerv:process.
lazyGlobals("nerv:internal/node-process", ["process"])
lazyGlobals("node:buffer", ["Buffer"])

lazyGlobals("nerv:internal/crypto", ["crypto"])

lazyGlobals("nerv:internal/url", ["URL", "URLSearchParams"])

lazyGlobals("nerv:internal/clone", ["structuredClone"])

lazyGlobals("nerv:internal/blob", ["Blob", "File"])

lazyGlobals("nerv:internal/formdata", ["FormData"])

// Bun's global, for code written for Bun.
lazyGlobals("nerv:internal/bun", ["Bun"])

lazyGlobals("nerv:internal/navigator", ["navigator"])

// Node's names: `global` for globalThis, and immediates as timers of no delay.
globalThis.global = globalThis
globalThis.setImmediate = (callback, ...args) => setTimeout(callback, 0, ...args)
globalThis.clearImmediate = (id) => clearTimeout(id)

lazyGlobals("nerv:internal/intl", ["Intl"])

lazyGlobals("nerv:internal/worker", ["Worker"])

// QuickJS compares by code units whatever the locale; this goes through Intl's collator, so
// `a.localeCompare(b, "ru")` sorts as it does elsewhere. The collator loads on first use.
let compareStrings

Object.defineProperty(String.prototype, "localeCompare", {
  value: function localeCompare(that, locales = undefined, options = undefined) {
    compareStrings ??= importSync("nerv:internal/intl").compareStrings

    return compareStrings(String(this), String(that), locales, options)
  },
  writable: true,
  configurable: true,
})
