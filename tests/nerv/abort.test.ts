import { expect, test } from "nerv:test"

const sleep = (ms: number): Promise<void> => {
  return new Promise((resolve) => setTimeout(resolve, ms))
}

test("an aborted controller gives its signal an AbortError", () => {
  const controller = new AbortController()

  expect(controller.signal.aborted).toBe(false)
  controller.abort()
  expect(controller.signal.aborted).toBe(true)
  expect((controller.signal.reason as DOMException).name).toBe("AbortError")
  expect(controller.signal.reason instanceof DOMException).toBe(true)
  expect(controller.signal.reason instanceof Error).toBe(true)
  expect(() => controller.signal.throwIfAborted()).toThrow("This operation was aborted")
})

test("a timeout signal aborts with a TimeoutError once the time is up", async () => {
  const signal = AbortSignal.timeout(15)

  expect(signal.aborted).toBe(false)
  await sleep(40)
  expect(signal.aborted).toBe(true)
  expect((signal.reason as DOMException).name).toBe("TimeoutError")
  expect((signal.reason as DOMException).code).toBe(23)
})

test("any follows the first signal that aborts", async () => {
  const controller = new AbortController()
  const signal = AbortSignal.any([controller.signal, AbortSignal.timeout(15)])

  controller.abort("by hand")
  expect(signal.reason).toBe("by hand")
  await sleep(40)
  expect(signal.reason).toBe("by hand")
})

test("listeners run in the order they were added", () => {
  const target = new EventTarget()
  const calls: string[] = []

  target.addEventListener("x", () => calls.push("first"))
  target.addEventListener("x", () => calls.push("second"))
  target.dispatchEvent(new Event("x"))

  expect(calls).toEqual(["first", "second"])
})

test("performance.now only goes forward", async () => {
  const before = performance.now()

  await sleep(10)

  expect(performance.now() - before).toBeGreaterThan(8)
})
