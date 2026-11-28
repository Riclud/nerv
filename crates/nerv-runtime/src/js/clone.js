// structuredClone for what the standard can clone without transfer: primitives, plain
// objects and arrays, Date, RegExp, Map, Set, ArrayBuffer and its views, errors and boxed
// primitives, cycles kept. Functions, symbols and class instances' prototypes cannot cross.

const ERRORS = { Error, EvalError, RangeError, ReferenceError, SyntaxError, TypeError, URIError }

const uncloneable = (value) => {
  return new DOMException(`${typeof value === "function" ? String(value).slice(0, 40) : String(value)} could not be cloned.`, "DataCloneError")
}

const tagOf = (value) => Object.prototype.toString.call(value).slice(8, -1)

const cloneBuffer = (buffer, seen) => {
  if (seen.has(buffer)) return seen.get(buffer)

  const copy = buffer.slice(0)

  seen.set(buffer, copy)

  return copy
}

const clone = (value, seen) => {
  if (typeof value === "function" || typeof value === "symbol") throw uncloneable(value)

  if (typeof value !== "object" || value === null) return value

  if (seen.has(value)) return seen.get(value)

  const tag = tagOf(value)

  if (tag === "Date") return new Date(value.getTime())

  if (tag === "RegExp") return new RegExp(value.source, value.flags)

  if (tag === "Boolean" || tag === "Number" || tag === "String" || tag === "BigInt") return Object(value.valueOf())

  if (value instanceof ArrayBuffer) return cloneBuffer(value, seen)

  if (ArrayBuffer.isView(value)) {
    const Type = value.constructor
    const buffer = cloneBuffer(value.buffer, seen)
    const length = value instanceof DataView ? value.byteLength : value.length

    return new Type(buffer, value.byteOffset, length)
  }

  if (value instanceof Map) {
    const copy = new Map()

    seen.set(value, copy)

    for (const [key, item] of value) copy.set(clone(key, seen), clone(item, seen))

    return copy
  }

  if (value instanceof Set) {
    const copy = new Set()

    seen.set(value, copy)

    for (const item of value) copy.add(clone(item, seen))

    return copy
  }

  if (value instanceof Error) {
    const Type = ERRORS[value.name] ?? Error
    const copy = new Type(value.message)

    seen.set(value, copy)

    if (value.stack !== undefined) copy.stack = value.stack

    if ("cause" in value) copy.cause = clone(value.cause, seen)

    return copy
  }

  if (tag !== "Object" && tag !== "Array") throw uncloneable(value)

  const copy = Array.isArray(value) ? new Array(value.length) : {}

  seen.set(value, copy)

  for (const key of Object.keys(value)) copy[key] = clone(value[key], seen)

  return copy
}

export const structuredClone = (value, options = undefined) => {
  if (options?.transfer?.length) {
    throw new DOMException("nerv does not transfer buffers yet", "DataCloneError")
  }

  return clone(value, new Map())
}
