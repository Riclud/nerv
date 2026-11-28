import { expect, test } from "nerv:test"

const order: string[] = []

test("tests run in declaration order", () => {
  order.push("first")
})

test("an async test finishes before the next one starts", async () => {
  await new Promise((resolve) => setTimeout(resolve, 20))
  order.push("second")
})

test("so the third sees both", () => {
  order.push("third")
  expect(order).toEqual(["first", "second", "third"])
})

test("a test sees the nerv modules", async () => {
  const { sha256 } = await import("nerv:hash")

  expect(sha256("abc")).toContain("ba7816bf")
})
