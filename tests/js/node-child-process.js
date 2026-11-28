// Node's child_process and process events as nerv copies them; node-child-process.expected
// is what Node 26 prints.
import { execFileSync, execSync, spawn, spawnSync } from "node:child_process"

const show = (...values) => console.log(JSON.stringify(values))

const events = await new Promise((resolve) => {
  const seen = []
  const child = spawn("sh", ["-c", "echo out; echo err >&2; exit 3"])

  child.stdout.setEncoding("utf8")
  child.stdout.on("data", (text) => seen.push(["stdout", text]))
  child.stderr.on("data", (bytes) => seen.push(["stderr", Buffer.isBuffer(bytes), bytes.toString()]))
  child.on("spawn", () => seen.push(["spawn", typeof child.pid]))
  child.on("exit", (code, signal) => seen.push(["exit", code, signal]))
  child.on("close", (code) => {
    seen.push(["close", code, child.exitCode])
    resolve(seen)
  })
})

show(events.filter(([name]) => name !== "stdout" && name !== "stderr"), events.filter(([name]) => name === "stdout" || name === "stderr").sort())

const fed = await new Promise((resolve) => {
  const child = spawn("cat", [], { stdio: ["pipe", "pipe", "inherit"] })

  let got = ""

  child.stdout.on("data", (bytes) => (got += bytes))
  child.on("close", () => resolve(got))
  child.stdin.write("fed ")
  child.stdin.end("in")
})

show(fed)

const missing = await new Promise((resolve) => {
  const child = spawn("no-such-program-anywhere", [], { stdio: "ignore" })

  child.on("error", (error) => resolve([error.code, child.pid]))
})

show(missing)

const killed = await new Promise((resolve) => {
  const child = spawn("sleep", ["5"], { stdio: "ignore" })

  child.on("exit", (code, signal) => resolve([code, signal, child.killed]))
  child.kill()
})

show(killed)

const ran = spawnSync("sh", ["-c", "printf hi; printf no >&2; exit 2"], { encoding: "utf8" })

show(ran.status, ran.signal, ran.stdout, ran.stderr, ran.error)
show(Buffer.isBuffer(spawnSync("echo", ["x"]).stdout), spawnSync("no-such-program-anywhere").error?.code)
show(spawnSync("cat", { input: "given" }).stdout.toString())
show(execFileSync("echo", ["file"]).toString(), execSync("echo $((2 + 3))", { encoding: "utf8" }))

try {
  execFileSync("false")
} catch (error) {
  show(error.status)
}

const module = await import(new URL("./hello-module.js", import.meta.url).href)

show(Object.keys(module))

process.on("uncaughtException", (error, origin) => {
  show("caught", error.message, origin)
})

setTimeout(() => {
  throw new Error("from a timer")
}, 0)

setTimeout(() => {
  void Promise.reject(new Error("not handled"))
}, 20)
