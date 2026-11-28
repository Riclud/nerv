import { expect, test } from "nerv:test"

test("this file leaves something in the global scope", () => {
  Object.assign(globalThis, { leftBehind: "a" })

  expect((globalThis as { leftBehind?: string }).leftBehind).toBe("a")
})
