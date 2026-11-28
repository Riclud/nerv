import { test } from "nerv:test"

test("passes first", () => {})

test("never finishes", () => new Promise(() => {}))

test("is never reached", () => {})
