import { expect, test } from "nerv:test"

// What a failing assertion says, without letting it fail this test.
const message = (fn: () => void): string => {
  try {
    fn()
  } catch (error) {
    return (error as Error).message
  }

  return "did not fail"
}

test("toBe uses Object.is", () => {
  expect(1).toBe(1)
  expect(NaN).toBe(NaN)
  expect(0).not.toBe(-0)
  expect({}).not.toBe({})
  expect("a").toBe("a")
})

test("toBe says what it expected and what it got", () => {
  expect(message(() => expect(1).toBe(2))).toBe(
    "expect(received).toBe(2)\n\nExpected: 2\nReceived: 1",
  )
  expect(message(() => expect("x").not.toBe("x"))).toBe(
    "expect(received).not.toBe(\"x\")\n\nExpected: not \"x\"\nReceived: \"x\"",
  )
})

test("toEqual compares deeply", () => {
  expect({ a: 1, b: [1, { c: 2 }] }).toEqual({ b: [1, { c: 2 }], a: 1 })
  expect([1, [2, [3]]]).toEqual([1, [2, [3]]])
  expect(new Date(5)).toEqual(new Date(5))
  expect(/a/g).toEqual(/a/g)
  expect(new Map([["a", { x: 1 }]])).toEqual(new Map([["a", { x: 1 }]]))
  expect(new Set([1, { y: 2 }])).toEqual(new Set([{ y: 2 }, 1]))
  expect(new Uint8Array([1, 2])).toEqual(new Uint8Array([1, 2]))
  expect(new Error("e")).toEqual(new Error("e"))
  expect(null).toEqual(null)
})

test("toEqual tells different values apart", () => {
  expect({ a: 1 }).not.toEqual({ a: 2 })
  expect({ a: 1 }).not.toEqual({ a: 1, b: 2 })
  expect({ a: 1, b: 2 }).not.toEqual({ a: 1 })
  expect([1, 2]).not.toEqual([1, 2, 3])
  expect([1]).not.toEqual({ 0: 1 })
  expect(new Date(5)).not.toEqual(new Date(6))
  expect(/a/g).not.toEqual(/a/i)
  expect(new Map([["a", 1]])).not.toEqual(new Map([["a", 2]]))
  expect(new Set([1])).not.toEqual(new Set([2]))
  expect(new Error("e")).not.toEqual(new Error("f"))
  expect(1).not.toEqual("1")
  expect(null).not.toEqual(undefined)
})

test("toEqual copes with cycles", () => {
  const left: { self?: unknown } = {}
  const right: { self?: unknown } = {}

  left.self = left
  right.self = right

  expect(left).toEqual(right)
})

test("truthiness and nothingness", () => {
  expect(1).toBeTruthy()
  expect("").toBeFalsy()
  expect(0).not.toBeTruthy()
  expect([]).toBeTruthy()
  expect(null).toBeNull()
  expect(undefined).not.toBeNull()
  expect(undefined).toBeUndefined()
  expect(null).not.toBeUndefined()
})

test("toContain looks in strings and arrays", () => {
  expect("hello").toContain("ell")
  expect([1, 2, 3]).toContain(2)
  expect([1, 2, 3]).not.toContain(4)
  expect("hello").not.toContain("xyz")
  expect(message(() => expect(42).toContain(4))).toContain("must be a string or an array")
})

test("numbers compare with toBeGreaterThan and toBeLessThan", () => {
  expect(3).toBeGreaterThan(2)
  expect(2).not.toBeGreaterThan(2)
  expect(2).toBeLessThan(3)
  expect(3n).toBeGreaterThan(2n)
  expect(message(() => expect(1).toBeGreaterThan(5))).toBe(
    "expect(received).toBeGreaterThan(5)\n\nExpected: > 5\nReceived: 1",
  )
})

test("toThrow checks the message", () => {
  const boom = () => {
    throw new Error("it went boom")
  }

  expect(boom).toThrow()
  expect(boom).toThrow("went boom")
  expect(boom).toThrow(/^it .* boom$/)
  expect(boom).not.toThrow("calm")
  expect(() => {}).not.toThrow()
  expect(message(() => expect(() => {}).toThrow())).toContain("the function did not throw")
  expect(message(() => expect(boom).toThrow("calm"))).toContain("Expected: \"calm\"")
  expect(message(() => expect(5).toThrow())).toContain("must be a function")
})
