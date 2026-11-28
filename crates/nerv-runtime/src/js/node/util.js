import { format as formatArgs, inspect as inspectValue } from "nerv:internal/inspect"

// Node's `util`, the part packages reach for. `inspect` and `format` are nerv's console
// itself, so they print what `console.log` prints.

const invalid = (name, type, value) => {
  return Object.assign(new TypeError(`The "${name}" argument must be of type ${type}. Received ${typeof value}`), {
    code: "ERR_INVALID_ARG_TYPE",
  })
}

export const format = (...args) => formatArgs(...args)

export const inspect = (value, options = undefined) => {
  return inspectValue(value, typeof options === "object" && options !== null ? options : undefined)
}

inspect.custom = Symbol.for("nodejs.util.inspect.custom")

export const promisify = (original) => {
  if (typeof original !== "function") throw invalid("original", "function", original)

  const custom = original[promisify.custom]

  if (typeof custom === "function") return custom

  const promised = function (...args) {
    return new Promise((resolve, reject) => {
      original.call(this, ...args, (error, value) => (error ? reject(error) : resolve(value)))
    })
  }

  Object.setPrototypeOf(promised, Object.getPrototypeOf(original))

  return Object.defineProperties(promised, Object.getOwnPropertyDescriptors(original))
}

promisify.custom = Symbol.for("nodejs.util.promisify.custom")

export const callbackify = (original) => {
  if (typeof original !== "function") throw invalid("original", "function", original)

  return function (...args) {
    const callback = args.pop()

    if (typeof callback !== "function") throw invalid("last argument", "function", callback)

    original.apply(this, args).then(
      (value) => queueMicrotask(() => callback(null, value)),
      (error) => queueMicrotask(() => callback(error ?? new Error("the promise was rejected with a falsy value"))),
    )
  }
}

export const inherits = (constructor, superConstructor) => {
  if (typeof constructor !== "function") throw invalid("ctor", "function", constructor)

  if (typeof superConstructor?.prototype !== "object") {
    throw invalid("superCtor.prototype", "object", superConstructor?.prototype)
  }

  Object.defineProperty(constructor, "super_", { value: superConstructor, writable: true, configurable: true })
  Object.setPrototypeOf(constructor.prototype, superConstructor.prototype)
}

// Warns once per code, on stderr, as Node does.
const warned = new Set()

export const deprecate = (fn, message, code = undefined) => {
  return function (...args) {
    const key = code ?? message

    if (!warned.has(key)) {
      warned.add(key)
      console.error(`(nerv) ${code ? `[${code}] ` : ""}DeprecationWarning: ${message}`)
    }

    return new.target ? Reflect.construct(fn, args, new.target) : fn.apply(this, args)
  }
}

const tagOf = (value) => Object.prototype.toString.call(value).slice(8, -1)

export const types = {
  isPromise: (value) => value instanceof Promise,
  isDate: (value) => tagOf(value) === "Date",
  isRegExp: (value) => tagOf(value) === "RegExp",
  isMap: (value) => tagOf(value) === "Map",
  isSet: (value) => tagOf(value) === "Set",
  isWeakMap: (value) => tagOf(value) === "WeakMap",
  isWeakSet: (value) => tagOf(value) === "WeakSet",
  isNativeError: (value) => value instanceof Error,
  isAsyncFunction: (value) => tagOf(value) === "AsyncFunction",
  isGeneratorFunction: (value) => tagOf(value) === "GeneratorFunction" || tagOf(value) === "AsyncGeneratorFunction",
  isArrayBuffer: (value) => value instanceof ArrayBuffer,
  isTypedArray: (value) => ArrayBuffer.isView(value) && !(value instanceof DataView),
  isUint8Array: (value) => value instanceof Uint8Array,
  isDataView: (value) => value instanceof DataView,
  isBoxedPrimitive: (value) => ["Number", "String", "Boolean", "BigInt", "Symbol"].includes(tagOf(value)) && typeof value === "object",
}

// Strict deep equality: the same types and prototypes, the same own keys, the same items.
const equal = (left, right, seen) => {
  if (Object.is(left, right)) return true

  if (typeof left !== "object" || typeof right !== "object" || left === null || right === null) return false

  if (Object.getPrototypeOf(left) !== Object.getPrototypeOf(right)) return false

  if (seen.get(left) === right) return true

  seen.set(left, right)

  if (left instanceof Date) return left.getTime() === right.getTime()

  if (left instanceof RegExp) return String(left) === String(right)

  if (left instanceof Map || left instanceof Set) {
    if (left.size !== right.size) return false

    if (left instanceof Set) return [...left].every((item) => right.has(item))

    return [...left].every(([key, value]) => right.has(key) && equal(value, right.get(key), seen))
  }

  const keys = Reflect.ownKeys(left).filter((key) => Object.prototype.propertyIsEnumerable.call(left, key))
  const others = Reflect.ownKeys(right).filter((key) => Object.prototype.propertyIsEnumerable.call(right, key))

  if (keys.length !== others.length) return false

  return keys.every((key) => Object.prototype.hasOwnProperty.call(right, key) && equal(left[key], right[key], seen))
}

export const isDeepStrictEqual = (left, right) => equal(left, right, new Map())

export const isArray = Array.isArray

const { TextDecoder, TextEncoder } = globalThis

export { TextDecoder, TextEncoder }

export default {
  format,
  inspect,
  promisify,
  callbackify,
  inherits,
  deprecate,
  types,
  isDeepStrictEqual,
  isArray,
  TextEncoder,
  TextDecoder,
}
