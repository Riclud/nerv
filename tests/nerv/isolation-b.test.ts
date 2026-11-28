import { expect, test } from "nerv:test"

test("another file starts with a fresh engine", () => {
  expect((globalThis as { leftBehind?: string }).leftBehind).toBeUndefined()
})
