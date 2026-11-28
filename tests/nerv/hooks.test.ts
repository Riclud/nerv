import { afterAll, afterEach, beforeAll, beforeEach, describe, expect, it, test } from "bun:test"

// Hooks run around the tests of their block, from the outside in and back out; the order
// is checked by the last test of the file.
const log: string[] = []

beforeAll(() => log.push("file beforeAll"))
beforeEach(() => log.push("file beforeEach"))
afterEach(() => log.push("file afterEach"))

test("a top-level test", () => {
  log.push("top")
})

describe("a block", () => {
  beforeAll(() => log.push("block beforeAll"))
  beforeEach(() => log.push("block beforeEach"))
  afterEach(() => log.push("block afterEach"))
  afterAll(() => log.push("block afterAll"))

  it("runs inside it", () => {
    log.push("inner")
  })

  describe("nested", () => {
    it("runs deeper", () => {
      log.push("deeper")
    })
  })
})

test("the hooks ran in order", () => {
  expect(log).toEqual([
    "file beforeAll",
    "file beforeEach",
    "top",
    "file afterEach",
    "block beforeAll",
    "file beforeEach",
    "block beforeEach",
    "inner",
    "block afterEach",
    "file afterEach",
    "file beforeEach",
    "block beforeEach",
    "deeper",
    "block afterEach",
    "file afterEach",
    "block afterAll",
    "file beforeEach",
  ])
})

test("the matchers Bun and Jest have", () => {
  expect([1, 2, 3]).toHaveLength(3)
  expect("text").toHaveLength(4)
  expect({ a: 1, b: { c: 2, d: 3 }, list: [{ x: 1, y: 2 }] }).toMatchObject({ b: { c: 2 }, list: [{ x: 1 }] })
  expect({ a: 1 }).not.toMatchObject({ a: 1, b: 2 })
  expect("hello world").toMatch(/wor/)
  expect("hello world").toMatch("lo w")
  expect(3).toBeGreaterThanOrEqual(3)
  expect(3).toBeLessThanOrEqual(3)
  expect(0).toBeDefined()
  expect(undefined).not.toBeDefined()
  expect(new Map()).toBeInstanceOf(Map)
  expect({ a: 1, b: undefined }).toEqual({ a: 1 })
  expect({ a: 1, b: undefined }).not.toStrictEqual({ a: 1 })
  expect(() => expect([1]).toHaveLength(2)).toThrow("length 2")
})
