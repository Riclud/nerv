import { test } from "nerv:test"

test("leaves a rejection behind", async () => {
  Promise.reject(new Error("nobody catches this"))
  await new Promise((resolve) => setTimeout(resolve, 10))
})
