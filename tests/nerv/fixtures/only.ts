import { test } from "nerv:test"

test("not selected", () => {
  throw new Error("never runs")
})

test.only("selected one", () => {})

test.only("selected two", () => {})
