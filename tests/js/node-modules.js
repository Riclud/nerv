// Node's path, util, events and os as nerv copies them. The expected output is what
// Node 26 prints for this file; the lines that differ on purpose are marked.
import path from "node:path"
import { basename as base } from "path"
import util from "node:util"
import { EventEmitter, once } from "node:events"
import os from "node:os"

const show = (...values) => console.log(JSON.stringify(values))

show(path.sep, path.delimiter, base === path.basename, path.posix === path)

for (const p of ["", ".", "/", "//a//b/../c/./d/", "a/../../b", "../x/..", "./", "/..", "a/b/"]) {
  show(p, path.normalize(p), path.dirname(p), path.basename(p), path.extname(p), path.isAbsolute(p))
}

show(path.join(), path.join("a", "", "b/", "../c"), path.join("/a", "/b"), path.join("", ""))
show(path.resolve("/a/b", "./c"), path.resolve("/a", "/b", "c/.."), path.resolve("/x/", "..", ".."))
show(path.relative("/a/b/c", "/a/d"), path.relative("/a", "/a/b/c"), path.relative("/a/b", "/a/b"), path.relative("/", "/x"))
show(path.basename("/a/b.txt", ".txt"), path.basename("/a/b.txt", "b.txt"), path.basename("a.tar.gz", ".gz"))

for (const name of ["file.txt", ".bashrc", "a.", "..", "x/y.z/", "...", "a.b.c"]) show(name, path.extname(name))

show(path.parse("/home/u/file.tar.gz"), path.parse("rel/x"), path.parse("/"), path.parse("name"))
show(path.format({ dir: "/a", base: "b.txt" }), path.format({ root: "/", name: "n", ext: "e" }), path.format({ name: "x", ext: ".y" }))

try {
  path.join("a", 1)
} catch (error) {
  show(error.code)
}

show(util.format("%s is %d", "x", 42, "extra"), util.format({ a: 1 }), util.format("%j", { b: [1] }))
show(util.inspect({ a: { b: { c: { d: 1 } } } }), util.inspect({ a: { b: { c: { d: 1 } } } }, { depth: null }))
show(util.inspect("str"), util.inspect([1, "a"]), typeof util.inspect.custom)
show(util.isDeepStrictEqual({ a: [1, { b: 2 }] }, { a: [1, { b: 2 }] }), util.isDeepStrictEqual([1], ["1"]), util.isDeepStrictEqual(new Map([[1, {}]]), new Map([[1, {}]])))
show(util.types.isPromise(Promise.resolve()), util.types.isDate(new Date()), util.types.isRegExp(/x/), util.types.isTypedArray(new Uint8Array()))
show(new util.TextEncoder().encode("é").length)

const sleep = (ms, value, callback) => setTimeout(() => callback(value === "bad" ? new Error(value) : null, value), ms)
const sleepy = util.promisify(sleep)

show(await sleepy(1, "slept"))

try {
  await sleepy(1, "bad")
} catch (error) {
  show(error.message)
}

const cb = util.callbackify(async (x) => x * 2)

show(await new Promise((resolve) => cb(21, (error, value) => resolve([error, value]))))

function Animal() {}
function Dog() {}

util.inherits(Dog, Animal)
show(new Dog() instanceof Animal, Dog.super_ === Animal)

const emitter = new EventEmitter()
const log = []

emitter.on("newListener", (name) => log.push(`new ${String(name)}`))
emitter.on("x", (v) => log.push(`a ${v}`))
emitter.prependListener("x", (v) => log.push(`first ${v}`))
emitter.once("x", (v) => log.push(`once ${v}`))
show(emitter.emit("x", 1), emitter.emit("x", 2), emitter.emit("nobody"), emitter.listenerCount("x"), emitter.eventNames())
show(log)

try {
  emitter.emit("error", new Error("boom"))
} catch (error) {
  show(error.message)
}

try {
  emitter.emit("error", "text")
} catch (error) {
  show(error.code, error.message)
}

const later = once(emitter, "ready")

emitter.emit("ready", 1, 2)
show(await later)

const removed = () => {}

emitter.on("y", removed)
emitter.off("y", removed)
show(emitter.listenerCount("y"), emitter.removeAllListeners().eventNames(), EventEmitter.defaultMaxListeners)

show(os.EOL, os.platform() === process.platform, typeof os.homedir(), os.tmpdir().endsWith("/"), os.endianness(), os.availableParallelism() > 0)

// The loopback interface reads the same on every Linux machine; the others are this one's.
const loopback = os.networkInterfaces().lo ?? []

show(loopback.find((entry) => entry.family === "IPv4"), typeof os.hostname())
