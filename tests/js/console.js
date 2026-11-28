// Every line below is printed by nerv and by Node alike (see the test in tests/run.rs).
const show = (...values) => console.log(...values)

// Primitives: top-level strings raw, nested strings quoted.
show("plain", 1, 1.5, -0, 0, NaN, Infinity, 10n, true, null, undefined)
show(Symbol("tag"), Symbol(), [Symbol.iterator])
show(["it's", 'say "hi"', "both ' and \"", "back`tick'\"", "tab\t\nnew", "\x1b[0m", ""])
show("é и 日本", ["é и 日本"])

// Objects and arrays.
show({}, [], { a: 1, b: "x" }, [1, 2, 3])
show({ "a-b": 1, 2: "two", valid_id: true, [Symbol("k")]: 1 })
show({ nested: { deeper: { deepest: { gone: 1 } } }, list: [[1, [2, [3, [4]]]]] })
show([undefined, null, [], {}], [, 1, , , 2], new Array(3))
show(Object.assign([1, 2], { extra: "yes" }))
show({ get a() { return 1 }, set b(v) {}, get c() { return 1 }, set c(v) {} })

// Map, Set and friends.
show(new Map([["a", 1], ["b", 2]]), new Set([1]), new Map(), new Set())
show(new Map([[{ k: 1 }, new Set(["v"])]]))
show(new Map([["x", new Map([["y", new Map([["z", new Map()]])]])]]))

// Cycles.
const loop = { name: "loop", list: [] }

loop.self = loop
loop.list.push(loop)
show(loop)

const left = {}
const right = { left }

left.right = right
show(left, right)

// Functions and classes.
class Base {}
class Child extends Base {
  x = 1
}

show(function named() {}, () => {}, async function later() {}, function* gen() {}, async () => {})
show(Base, Child, class {}, Math.max)
show(new Base(), new Child(), Object.create(null), Object.assign(Object.create(null), { a: 1 }))
show(Object.assign(function tagged() {}, { extra: 1 }))

// Dates, patterns, typed arrays, buffers, boxed values, promises.
show(new Date(0), new Date(NaN), /a+b/gi)
show(new Uint8Array([1, 2, 3]), new Float64Array(2), new Uint8Array(0), new BigInt64Array(1))
show(new ArrayBuffer(3), Object(1), Object("s"), Object(true))
show(Promise.resolve(1), new Promise(() => {}), Promise.reject(new Error("x")).catch(() => {}) && 1)

// Line breaking: 72 characters is the limit, more goes one entry per line.
show({ aaaaaaaaaa: "aaaaaaaaaa", bbbbbbbbbb: "bbbbbbbbbb", cccccccccc: "cccccccccc" })
show({ aaaaaaaaaa: "aaaaaaaaaa", bbbbbbbbbb: "bbbbbbbbbb", cccccccccc: "cccccccccc", d: 1 })
show(["aaaaaaaaaaaaaaaaaaaa", "bbbbbbbbbbbbbbbbbbbb", "cccccccccccccccccccc", "dddddd"])
show({ a: { b: { c: {} } } }, { a: { b: { c: { d: 1 } } } })
show({ list: [{ id: 1, name: "one", tags: ["a", "b"] }, { id: 2, name: "two", tags: [] }] })

// Long arrays: grouped in columns, cut after 100.
show(Array.from({ length: 10 }, (_, i) => i))
show(Array.from({ length: 30 }, (_, i) => i * 1000))
show(Array.from({ length: 120 }, (_, i) => i))
show(Array.from({ length: 8 }, (_, i) => "item" + i))
show(new Set(Array.from({ length: 120 }, (_, i) => i)).size, [..."abcdefghij"])

// Errors: extra own properties. The stacks are made up, so they read the same everywhere;
// QuickJS keeps the "Name: message" line out of `stack`, V8 puts it in.
const withStack = (error, frames) => {
  const head = globalThis.process?.release?.name === "node" ? `${error.name}: ${error.message}\n` : ""

  error.stack = head + frames

  return error
}

const failed = withStack(new TypeError("broken"), "    at run (app.js:3:9)\n    at main (app.js:9:1)")

Object.assign(failed, { code: "E_BROKEN", detail: { n: 1 } })
show(failed)
show({ failure: withStack(new RangeError("nested"), "    at inner (app.js:5:5)") })
show(withStack(new Error("no extras"), "    at only (app.js:1:1)"))
show([withStack(new Error("in a list"), "    at item (app.js:2:2)")])
show(withStack(new Error("with cause", { cause: withStack(new Error("the cause"), "    at deep (app.js:7:7)") }), "    at top (app.js:8:8)"))
show(Object.assign(new Error("no frames"), { stack: "" }))

// Format specifiers.
show("%s is %d years and %i, %f", "Ann", 42.5, 42.9, "3.5abc", "extra", { x: 1 })
show("%s %s %s %s %s", "str", 12, -0, 5n, Symbol("s"))
show("%s", { a: 1 }, "%s", [1, [2]])
show("%s", { toString() { return "custom" } }, class K { toString() { return "k" } })
show("%d %d %d %i %f", "0x10", 5n, {}, "12px", "1.5e3")
show("%j %j", { a: [1, "x"] }, "str", undefined)
show("%o and %O", { a: { b: { c: { d: {} } } } }, { a: { b: { c: { d: {} } } } })
show("100%", "done", "%% %c styled", "color: red", "after")
show("%s", "only")
show("%", 1, "%x", 2, "%s")
show("%%", "kept")
show("%% alone")
show("no specifiers", { a: 1 }, "tail", 3)

const custom = Symbol.for("nodejs.util.inspect.custom")

class Tagged {
  [custom](depth) {
    return `Tagged<${depth}>`
  }
}

class Wrapped {
  [custom]() {
    return { wrapped: [1, 2] }
  }
}

class Tall {
  [custom]() {
    return "one\ntwo"
  }
}

console.log(new Tagged(), [new Tagged()], { a: { b: new Tagged() } })
console.log(new Wrapped(), { w: new Wrapped() }, { t: new Tall() })

class ValidationError extends Error {}

class NamedError extends Error {
  get name() {
    return "OtherError"
  }
}

show(withStack(new ValidationError("kept the name"), "    at v (app.js:1:1)"))
show(withStack(new NamedError("another name"), "    at n (app.js:2:2)"))
show({ in: withStack(new NamedError("nested"), "    at n (app.js:3:3)") })
