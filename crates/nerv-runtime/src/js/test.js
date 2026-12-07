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

// A `describe` block: its name goes before its tests' names, and its hooks run around them.
// The file itself is the outermost one.
const scope = (name, parent) => {
  return { name, parent, beforeEach: [], afterEach: [], beforeAll: [], afterAll: [], tests: 0, started: false, done: 0 }
}

let current = scope("", null)

const chainOf = (inner) => {
  const chain = []

  for (let each = inner; each; each = each.parent) chain.unshift(each)

  return chain
}

const register = (name, fn, flags) => {
  if (typeof fn !== "function") throw new TypeError(`test "${name}" needs a function`)

  const chain = chainOf(current)
  const prefix = chain.map((each) => each.name).filter(Boolean)

  for (const each of chain) each.tests += 1

  queue.push({ name: [...prefix, String(name)].join(" > "), fn, chain, ...flags })
}

export const test = (name, fn) => register(name, fn, {})

test.skip = (name, fn) => register(name, fn, { skip: true })

// Only the tests marked `only` run, in this file.
test.only = (name, fn) => register(name, fn, { only: true })

test.todo = (name) => register(name, () => {}, { skip: true })

export const it = test

/** Groups tests under a name; the hooks set inside apply to them only. */
export const describe = (name, body) => {
  const outer = current

  current = scope(String(name), outer)

  try {
    body()
  } finally {
    current = outer
  }
}

describe.skip = (name, body) => {
  const before = queue.length

  describe(name, body)

  for (const entry of queue.slice(before)) entry.skip = true
}

const hook = (kind) => (fn) => {
  if (typeof fn !== "function") throw new TypeError(`${kind} needs a function`)

  current[kind].push(fn)
}

export const beforeEach = hook("beforeEach")

export const afterEach = hook("afterEach")

export const beforeAll = hook("beforeAll")

export const afterAll = hook("afterAll")

// A method spy: stands in for `object[name]`, counts its calls and runs what
// mockImplementation gives it. mockRestore puts the original back.
export const spyOn = (object, name) => {
  if (object === null || (typeof object !== "object" && typeof object !== "function"))
    throw new TypeError("spyOn needs an object")

  if (typeof object[name] !== "function")
    throw new TypeError(`spyOn: ${inspect(name)} is not a function`)

  const original = object[name]
  const calls = []
  let standIn = null

  const mock = (...args) => {
    calls.push(args)

    return standIn ? standIn(...args) : undefined
  }

  mock.calls = calls
  mock.mockImplementation = (fn) => {
    standIn = fn

    return mock
  }
  mock.mockReturnValue = (value) => mock.mockImplementation(() => value)
  mock.mockRestore = () => {
    object[name] = original
  }

  object[name] = mock

  return mock
}

const show = (value) => inspect(value)

const isObject = (value) => typeof value === "object" && value !== null

// Keys whose value is undefined count as missing, as in Bun's and Jest's toEqual.
const definedKeys = (value) => Object.keys(value).filter((key) => value[key] !== undefined)

const sameEntries = (left, right, seen) => {
  const keys = definedKeys(left)

  if (keys.length !== definedKeys(right).length) return false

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

// `received` has at least what `expected` has: objects by their keys, arrays item by item.
const matchesObject = (received, expected, seen) => {
  if (!isObject(expected) || !isObject(received)) return equals(received, expected)

  if (seen.some(([a, b]) => a === received && b === expected)) return true

  const path = [...seen, [received, expected]]

  if (Array.isArray(expected)) {
    if (!Array.isArray(received) || received.length !== expected.length) return false

    return expected.every((item, index) => matchesObject(received[index], item, path))
  }

  if (expected instanceof Date || expected instanceof RegExp || expected instanceof Map || expected instanceof Set) {
    return equals(received, expected)
  }

  return Object.keys(expected).every((key) => key in received && matchesObject(received[key], expected[key], path))
}

// toStrictEqual also tells undefined keys from missing ones, and classes apart.
const strictlyShaped = (left, right) => {
  if (!isObject(left) || !isObject(right)) return true

  if (Object.getPrototypeOf(left) !== Object.getPrototypeOf(right)) return false

  const keys = Object.keys(left)

  if (keys.length !== Object.keys(right).length) return false

  return keys.every((key) => Object.hasOwn(right, key) && strictlyShaped(left[key], right[key]))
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

  toBeGreaterThanOrEqual: (received, expected) => {
    mustBe("a number", isNumeric, received)

    return { pass: received >= expected, expected: `>= ${show(expected)}`, received: show(received) }
  },

  toBeLessThanOrEqual: (received, expected) => {
    mustBe("a number", isNumeric, received)

    return { pass: received <= expected, expected: `<= ${show(expected)}`, received: show(received) }
  },

  toBeDefined: (received) => ({ pass: received !== undefined, received: show(received) }),

  toBeInstanceOf: (received, expected) => ({
    pass: received instanceof expected,
    expected: `an instance of ${expected?.name ?? show(expected)}`,
    received: show(received),
  }),

  toHaveLength: (received, expected) => {
    mustBe("something with a length", (v) => v !== null && v !== undefined && typeof v.length === "number", received)

    return { pass: received.length === expected, expected: `length ${show(expected)}`, received: `length ${received.length}` }
  },

  toMatch: (received, expected) => {
    mustBe("a string", (v) => typeof v === "string", received)

    const pass = typeof expected === "string" ? received.includes(expected) : new RegExp(expected).test(received)

    return { pass, expected: show(expected), received: show(received) }
  },

  toMatchObject: (received, expected) => ({
    pass: matchesObject(received, expected, []),
    expected: show(expected),
    received: show(received),
  }),

  toStrictEqual: (received, expected) => ({
    pass: equals(received, expected) && strictlyShaped(received, expected),
    expected: show(expected),
    received: show(received),
  }),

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

// The `beforeAll`s of the blocks this test opens, then every `beforeEach` from the outside
// in, the test, and every `afterEach` from the inside out, which run even when it failed.
const withHooks = (chain, fn) => async () => {
  for (const each of chain) {
    if (each.started) continue

    each.started = true

    for (const before of each.beforeAll) await before()
  }

  for (const each of chain) for (const before of each.beforeEach) await before()

  let failure = null

  try {
    await fn()
  } catch (error) {
    failure = { error }
  }

  for (const each of [...chain].reverse()) {
    for (const after of each.afterEach) {
      try {
        await after()
      } catch (error) {
        failure ??= { error }
      }
    }
  }

  if (failure) throw failure.error
}

// The `afterAll`s of the blocks whose last test this was.
const closeBlocks = async (chain) => {
  for (const each of [...chain].reverse()) {
    each.done += 1

    if (each.done !== each.tests || !each.started) continue

    for (const after of each.afterAll) await after()
  }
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

  for (const { name, fn, chain, skip, only } of queue) {
    if (skip || (onlyMarked && !only)) {
      console.log(`  - ${name} (skipped)`)
      opSync("test.end", "skipped")
      await closeBlocks(chain)

      continue
    }

    await runOne(name, withHooks(chain, fn))
    await closeBlocks(chain)
  }

  onUncaught()
}
