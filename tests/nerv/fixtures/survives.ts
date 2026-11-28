import { exit } from "nerv:process"
import { test } from "nerv:test"

const tick = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms))

test("calls exit", () => {
  exit(3)
})

test("throws in a timer", async () => {
  setTimeout(() => {
    throw new Error("thrown later")
  }, 1)

  await tick(20)
})

test("leaves two rejections behind", async () => {
  void Promise.reject(new Error("first"))
  void Promise.reject(new Error("second"))

  await tick(5)
})

test("still runs after them", async () => {
  await tick(1)
})
