// Node's assert, module, tty, process and v8 as nerv copies them; node-more.expected is
// what Node 26 prints.
import assert, { AssertionError, deepStrictEqual, strictEqual, throws } from "node:assert"
import strict from "node:assert/strict"
import { builtinModules, createRequire, isBuiltin } from "node:module"
import nodeProcess, { env } from "node:process"
import tty from "node:tty"
import v8 from "node:v8"

const show = (value) => console.log(JSON.stringify(value))

const failure = (call) => {
  try {
    call()
  } catch (error) {
    return [error.name, error.code, error instanceof AssertionError, error.message.split("\n")[0]]
  }

  return "no error"
}

show(failure(() => assert(1)))
show(failure(() => assert(0, "zero is falsy")))
show(failure(() => strictEqual(1, "1")))
show(failure(() => assert.equal(1, "1")))
show(failure(() => deepStrictEqual({ a: [1, { b: 2 }] }, { a: [1, { b: 2 }] })))
show(failure(() => deepStrictEqual({ a: 1 }, { a: "1" }, "not the same")))
show(failure(() => assert.deepEqual({ a: 1 }, { a: "1" })))
show(failure(() => throws(() => { throw new TypeError("bad") }, TypeError)))
show(failure(() => throws(() => { throw new TypeError("bad") }, /bad/)))
show(failure(() => throws(() => { throw new TypeError("bad") }, { name: "TypeError", message: "bad" })))
show(failure(() => throws(() => {})))
show(failure(() => assert.match("abc", /b/)))
show(strict === assert.strict, typeof assert.rejects)

try {
  await assert.rejects(Promise.reject(new Error("no")), /no/)
  show("rejected as expected")
} catch (error) {
  show(error.message)
}

const require = createRequire(import.meta.url)

show([typeof require, isBuiltin("fs"), isBuiltin("node:path"), isBuiltin("left-pad"), builtinModules.includes("stream")])
show(require("path").join("a", "b"))
show([nodeProcess === globalThis.process, env === process.env, typeof tty.isatty(1), v8.startupSnapshot.isBuildingSnapshot()])
