import { inspect } from "nerv:internal/inspect"
import { isDeepStrictEqual } from "node:util"

// Node's assert, the common checks. A failed one throws an AssertionError with Node's code.

export class AssertionError extends Error {
  constructor({ message, actual, expected, operator } = {}) {
    super(message ?? `${inspect(actual)} ${operator} ${inspect(expected)}`)
    this.code = "ERR_ASSERTION"
    this.actual = actual
    this.expected = expected
    this.operator = operator
    this.generatedMessage = message === undefined
  }

  get name() {
    return "AssertionError"
  }
}

const fail = (message, actual, expected, operator) => {
  if (message instanceof Error) throw message

  throw new AssertionError({ message, actual, expected, operator })
}

const loose = (left, right) => left == right || (Number.isNaN(left) && Number.isNaN(right))

const looseDeep = (left, right) => {
  if (loose(left, right)) return true

  if (typeof left !== "object" || typeof right !== "object" || left === null || right === null) return false

  const keys = Object.keys(left)

  return keys.length === Object.keys(right).length && keys.every((key) => looseDeep(left[key], right[key]))
}

export const ok = (value, message = undefined) => {
  if (!value) fail(message ?? "The expression evaluated to a falsy value", value, true, "==")
}

export const equal = (actual, expected, message = undefined) => {
  if (!loose(actual, expected)) fail(message, actual, expected, "==")
}

export const notEqual = (actual, expected, message = undefined) => {
  if (loose(actual, expected)) fail(message, actual, expected, "!=")
}

export const strictEqual = (actual, expected, message = undefined) => {
  if (Object.is(actual, expected)) return

  fail(message ?? `Expected values to be strictly equal:\n\n${inspect(actual)} !== ${inspect(expected)}\n`, actual, expected, "strictEqual")
}

export const notStrictEqual = (actual, expected, message = undefined) => {
  if (Object.is(actual, expected)) fail(message, actual, expected, "notStrictEqual")
}

export const deepEqual = (actual, expected, message = undefined) => {
  if (!looseDeep(actual, expected)) fail(message, actual, expected, "deepEqual")
}

export const deepStrictEqual = (actual, expected, message = undefined) => {
  if (isDeepStrictEqual(actual, expected)) return

  fail(message ?? `Expected values to be strictly deep-equal:\n\n${inspect(actual)} !== ${inspect(expected)}\n`, actual, expected, "deepStrictEqual")
}

export const notDeepStrictEqual = (actual, expected, message = undefined) => {
  if (isDeepStrictEqual(actual, expected)) fail(message, actual, expected, "notDeepStrictEqual")
}

// What a thrown error must match: a class, a RegExp on its message, an object of fields,
// or a function that says yes.
const matches = (error, expected) => {
  if (expected === undefined) return true

  if (expected instanceof RegExp) return expected.test(String(error?.message ?? error))

  if (typeof expected === "function" && expected.prototype !== undefined && error instanceof expected) return true

  if (typeof expected === "function") return expected.prototype === undefined ? expected(error) === true : false

  return Object.keys(expected).every((key) => {
    const want = expected[key]

    return want instanceof RegExp ? want.test(error?.[key]) : isDeepStrictEqual(error?.[key], want)
  })
}

export const throws = (fn, expected = undefined, message = undefined) => {
  try {
    fn()
  } catch (error) {
    if (!matches(error, typeof expected === "string" ? undefined : expected)) throw error

    return
  }

  fail(typeof expected === "string" ? expected : message ?? "Missing expected exception.", undefined, expected, "throws")
}

export const doesNotThrow = (fn, message = undefined) => {
  try {
    fn()
  } catch (error) {
    fail(message ?? `Got unwanted exception.\nActual message: "${error?.message}"`, error, undefined, "doesNotThrow")
  }
}

export const rejects = async (promise, expected = undefined, message = undefined) => {
  try {
    await (typeof promise === "function" ? promise() : promise)
  } catch (error) {
    if (!matches(error, typeof expected === "string" ? undefined : expected)) throw error

    return
  }

  fail(typeof expected === "string" ? expected : message ?? "Missing expected rejection.", undefined, expected, "rejects")
}

export const match = (text, pattern, message = undefined) => {
  if (!pattern.test(text)) fail(message ?? `The input did not match the regular expression ${pattern}. Input:\n\n${inspect(text)}\n`, text, pattern, "match")
}

const assert = (value, message = undefined) => ok(value, message)

Object.assign(assert, { ok, equal, notEqual, strictEqual, notStrictEqual, deepEqual, deepStrictEqual, notDeepStrictEqual, throws, doesNotThrow, rejects, match, AssertionError, fail: (message) => fail(message ?? "Failed", undefined, undefined, "fail") })

assert.strict = assert

export const strict = assert

export default assert
