import { onUncaught } from "nerv:internal/control"
import { opSync } from "nerv:internal/ops"
import { inspect } from "nerv:internal/inspect"

const queue = []

export class AssertionError extends Error {}

// On the prototype, so it is not an own property that an inspector would list.
Object.defineProperty(AssertionError.prototype, "name", {
  value: "AssertionError",
  writable: true,
  configurable: true,
})

const register = (name, fn, flags) => {
  if (typeof fn !== "function") throw new TypeError(`test "${name}" needs a function`)

  queue.push({ name: String(name), fn, ...flags })
}

export const test = (name, fn) => register(name, fn, {})

test.skip = (name, fn) => register(name, fn, { skip: true })

// Only the tests marked `only` run, in this file.
test.only = (name, fn) => register(name, fn, { only: true })

const show = (value) => inspect(value)

const isObject = (value) => typeof value === "object" && value !== null

const sameEntries = (left, right, seen) => {
  const keys = Object.keys(left)

  if (keys.length !== Object.keys(right).length) return false

  return keys.every((key) => {
    return Object.hasOwn(right, key) && equals(left[key], right[key], seen)
  })
}

const sameMap = (left, right, seen) => {
  if (left.size !== right.size) return false

  return [...left].every(([key, value]) => {
    if (right.has(key)) return equals(value, right.get(key), seen)

    return [...right].some(([other, otherValue]) => {
      return equals(key, other, seen) && equals(value, otherValue, seen)
    })
  })
}

const sameSet = (left, right, seen) => {
  if (left.size !== right.size) return false

  return [...left].every((item) => {
    return right.has(item) || [...right].some((other) => equals(item, other, seen))
  })
}

// Deep equality: own enumerable string keys, arrays, Map, Set, Date, RegExp and errors.
// Classes and prototypes are not compared, and neither are symbol keys.
const equals = (left, right, seen = []) => {
  if (Object.is(left, right)) return true
  if (!isObject(left) || !isObject(right)) return false

  const tag = Object.prototype.toString.call(left)

  if (tag !== Object.prototype.toString.call(right)) return false
  // A pair already being compared up the stack counts as equal; that ends cycles.
  if (seen.some(([a, b]) => a === left && b === right)) return true

  const path = [...seen, [left, right]]

  if (left instanceof Date) return Object.is(left.getTime(), right.getTime())
  if (left instanceof RegExp) return String(left) === String(right)
  if (left instanceof Map) return sameMap(left, right, path)
  if (left instanceof Set) return sameSet(left, right, path)

  if (left instanceof Error) {
    const same = left.name === right.name && left.message === right.message

    return same && sameEntries(left, right, path)
  }

  if (Array.isArray(left) && left.length !== right.length) return false
  if (ArrayBuffer.isView(left) && left.length !== right.length) return false

  return sameEntries(left, right, path)
}

const attempt = (fn) => {
  try {
    fn()
  } catch (thrown) {
    return { threw: true, thrown }
  }

  return { threw: false }
}

const messageOf = (thrown) => (thrown instanceof Error ? thrown.message : String(thrown))

const mustBe = (what, check, value) => {
  if (!check(value)) {
    throw new AssertionError(`received value must be ${what}, but it is ${show(value)}`)
  }
}

const isNumeric = (value) => typeof value === "number" || typeof value === "bigint"

// A matcher answers whether it passed, what it expected (when it takes an argument) and
// what it received; the message around that is made in one place.
const matchers = {
  toBe: (received, expected) => ({
    pass: Object.is(received, expected),
    expected: show(expected),
    received: show(received),
  }),

  toEqual: (received, expected) => ({
    pass: equals(received, expected),
    expected: show(expected),
    received: show(received),
  }),

  toBeTruthy: (received) => ({ pass: Boolean(received), received: show(received) }),

  toBeFalsy: (received) => ({ pass: !received, received: show(received) }),

  toBeNull: (received) => ({ pass: received === null, received: show(received) }),

  toBeUndefined: (received) => ({
    pass: received === undefined,
    received: show(received),
  }),

  toContain: (received, expected) => {
    const isText = typeof received === "string"

    mustBe("a string or an array", (v) => typeof v === "string" || Array.isArray(v), received)

    if (isText && typeof expected !== "string") {
      throw new AssertionError(`a string can only contain a string, not ${show(expected)}`)
    }

    return {
      pass: received.includes(expected),
      expected: show(expected),
      received: show(received),
    }
  },

  toBeGreaterThan: (received, expected) => {
    mustBe("a number", isNumeric, received)

    return { pass: received > expected, expected: `> ${show(expected)}`, received: show(received) }
  },

  toBeLessThan: (received, expected) => {
    mustBe("a number", isNumeric, received)

    return { pass: received < expected, expected: `< ${show(expected)}`, received: show(received) }
  },

  // A function is called; after `.rejects` the received value is the rejection itself.
  toThrow: (received, expected, state) => {
    const isText = typeof expected === "string"

    if (expected !== undefined && !isText && !(expected instanceof RegExp)) {
      throw new TypeError("toThrow takes a message substring or a RegExp")
    }

    if (state.mode !== "rejects") mustBe("a function", (v) => typeof v === "function", received)

    const outcome = state.mode === "rejects" ? { threw: true, thrown: received } : attempt(received)
    let pass = outcome.threw

    if (pass && isText) pass = messageOf(outcome.thrown).includes(expected)

    if (pass && expected instanceof RegExp) {
      expected.lastIndex = 0
      pass = expected.test(messageOf(outcome.thrown))
    }

    return {
      pass,
      expected: expected === undefined ? undefined : show(expected),
      received: outcome.threw ? `thrown ${show(outcome.thrown)}` : "the function did not throw",
    }
  },
}

const label = (state) => {
  const parts = [state.mode === "plain" ? "" : `.${state.mode}`, state.not ? ".not" : ""]

  return parts.join("")
}

const check = (name, args, received, state) => {
  const result = matchers[name](received, args[0], state)

  if (result.pass !== state.not) return

  const lines = [`expect(received)${label(state)}.${name}(${args.map(show).join(", ")})`, ""]

  if (result.expected !== undefined) {
    lines.push(`Expected: ${state.not ? "not " : ""}${result.expected}`)
  }

  lines.push(`Received: ${result.received}`)

  throw new AssertionError(lines.join("\n"))
}

// The value a promise settled with, for `.resolves` and `.rejects`.
const settled = async (promise, state) => {
  if (typeof promise?.then !== "function") {
    throw new AssertionError(`received value must be a promise, but it is ${show(promise)}`)
  }

  let outcome

  try {
    outcome = { resolved: true, value: await promise }
  } catch (reason) {
    outcome = { resolved: false, value: reason }
  }

  if (state.mode === "resolves" && !outcome.resolved) {
    throw new AssertionError(`expected the promise to resolve, but it rejected with ${show(outcome.value)}`)
  }

  if (state.mode === "rejects" && outcome.resolved) {
    throw new AssertionError(`expected the promise to reject, but it resolved with ${show(outcome.value)}`)
  }

  return outcome.value
}

const assertions = (received, state) => {
  const api = {}

  for (const name of Object.keys(matchers)) {
    api[name] = (...args) => {
      if (state.mode === "plain") return check(name, args, received, state)

      return settled(received, state).then((value) => check(name, args, value, state))
    }
  }

  const modifier = (key, next) => {
    Object.defineProperty(api, key, { get: () => assertions(received, { ...state, ...next }) })
  }

  modifier("not", { not: !state.not })

  if (state.mode === "plain") {
    modifier("resolves", { mode: "resolves" })
    modifier("rejects", { mode: "rejects" })
  }

  return api
}

export const expect = (received) => assertions(received, { mode: "plain", not: false })

const indent = (text) => {
  return text
    .split("\n")
    .map((line) => (line === "" ? line : `    ${line}`))
    .join("\n")
}

// Frames inside nerv itself (the matchers, the runner) tell the reader nothing.
const describeFailure = (error) => {
  const text = error instanceof Error ? inspect(error) : `thrown: ${inspect(error)}`

  return text
    .split("\n")
    .filter((line) => !line.includes("(nerv:"))
    .join("\n")
}

// Rejects the running test. An error thrown in a timer or a rejection nobody handled belongs
// to the test that is running when it surfaces, as in Bun and Jest.
let failRunning

const UNCAUGHT = { exception: "Uncaught", rejection: "Uncaught (in promise)" }

class Uncaught {
  constructor(error, origin) {
    this.error = error
    this.origin = origin
  }
}

const describeOutcome = (outcome) => {
  if (!(outcome instanceof Uncaught)) return describeFailure(outcome)

  return `${UNCAUGHT[outcome.origin]} ${describeFailure(outcome.error)}`
}

// Settles when the test does, or when something uncaught fails it first. The test is called
// here, not in a Promise executor, so its stack has no frame of the runner's own.
const attemptTest = (fn) => {
  const failed = new Promise((_, reject) => {
    failRunning = reject
  })

  const run = async () => fn()

  return Promise.race([run(), failed])
}

// Outside a test there is nothing to blame, so the error ends the file, as without a runner.
const onError = (error, origin) => {
  if (!failRunning) throw error

  failRunning(new Uncaught(error, origin))
}

const runOne = async (name, fn) => {
  const started = Date.now()

  opSync("test.begin", name)

  try {
    await attemptTest(fn)
  } catch (outcome) {
    console.log(`  ✗ ${name}`)
    console.log(indent(describeOutcome(outcome)))
    opSync("test.end", "failed")

    return
  } finally {
    failRunning = undefined
  }

  console.log(`  ✓ ${name} (${Date.now() - started}ms)`)
  opSync("test.end", "passed")
}

// Runs the registered tests one after another; the test file's own module has finished
// evaluating by then. The progress goes to the runtime through `test.begin` and `test.end`,
// so it knows which test was running if the loop ends underneath it.
export const runAll = async () => {
  const onlyMarked = queue.some((entry) => entry.only)

  onUncaught(onError)

  for (const { name, fn, skip, only } of queue) {
    if (skip || (onlyMarked && !only)) {
      console.log(`  - ${name} (skipped)`)
      opSync("test.end", "skipped")

      continue
    }

    await runOne(name, fn)
  }

  onUncaught()
}
