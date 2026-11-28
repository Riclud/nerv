import { expect, test } from "nerv:test"

test("passes", () => {
  expect(1 + 1).toBe(2)
})

test("fails on toBe", () => {
  expect(1).toBe(2)
})

test.skip("is skipped", () => {
  throw new Error("never runs")
})

test("passes after a wait", async () => {
  await new Promise((resolve) => setTimeout(resolve, 5))
  expect(true).toBeTruthy()
})

test("throws", async () => {
  throw new Error("boom")
})

test("fails on toEqual", () => {
  expect({ a: [1, { b: 2 }] }).toEqual({ a: [1, { b: 3 }] })
})

test("runs after the failures", () => {
  console.log("printed by a test")
})
