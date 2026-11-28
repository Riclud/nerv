import { expect, test } from "nerv:test"

const later = <T>(value: T, ms = 5): Promise<T> => {
  return new Promise((resolve) => setTimeout(() => resolve(value), ms))
}

const message = async (promise: Promise<unknown>): Promise<string> => {
  try {
    await promise
  } catch (error) {
    return (error as Error).message
  }

  return "did not fail"
}

test("a test can wait on timers", async () => {
  const started = Date.now()

  await later(null, 20)

  expect(Date.now() - started).toBeGreaterThan(15)
})

test("resolves checks the value a promise settles with", async () => {
  await expect(later(7)).resolves.toBe(7)
  await expect(later({ a: [1] })).resolves.toEqual({ a: [1] })
  await expect(later(1)).resolves.not.toBe(2)
})

test("rejects checks the reason", async () => {
  const failing = async (): Promise<void> => {
    throw new TypeError("not like this")
  }

  await expect(failing()).rejects.toThrow("not like this")
  await expect(failing()).rejects.toThrow(/like/)
  await expect(failing()).rejects.not.toThrow("fine")
})

test("resolves and rejects fail when the promise does the other thing", async () => {
  expect(await message(expect(Promise.reject(new Error("no"))).resolves.toBe(1))).toContain(
    "expected the promise to resolve, but it rejected",
  )
  expect(await message(expect(Promise.resolve(1)).rejects.toThrow())).toContain(
    "expected the promise to reject, but it resolved with 1",
  )
  expect(await message(expect(5).resolves.toBe(5))).toContain("must be a promise")
})

test("a failed async assertion fails with the same message", async () => {
  expect(await message(expect(later(1)).resolves.toBe(2))).toBe(
    "expect(received).resolves.toBe(2)\n\nExpected: 2\nReceived: 1",
  )
})
