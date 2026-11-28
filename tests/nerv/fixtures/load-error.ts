import { test } from "nerv:test"

test("never registered", () => {})

throw new Error("broken before any test")
