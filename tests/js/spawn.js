import { spawn, spawnSync } from "nerv:process"

// Programs started from a script: pipes both ways, exit codes, signals, and the sync form.
const show = (value) => console.log(JSON.stringify(value))
const decode = (bytes) => new TextDecoder().decode(bytes)

const echo = await spawn("echo", ["hello", "from echo"])

show([typeof echo.pid, await new Response(echo.stdout).text(), await echo.exited, echo.exitCode])

const cat = await spawn("cat", [], { stdin: "pipe" })

await cat.stdin.write("line one\n")
await cat.stdin.write(new TextEncoder().encode("line two\n"))
await cat.stdin.end()
show([await new Response(cat.stdout).text(), await cat.exited])

const failing = await spawn("sh", ["-c", "echo oops >&2; exit 3"], { stderr: "pipe", stdout: "ignore" })

show([failing.stdout, await new Response(failing.stderr).text(), await failing.exited, failing.exitCode])

const sleeper = await spawn("sleep", ["10"])

sleeper.kill()
show([await sleeper.exited, sleeper.exitCode, sleeper.signalCode, sleeper.killed])

const where = await spawn("pwd", [], { cwd: "/" })

show(await new Response(where.stdout).text())

const env = await spawn("sh", ["-c", "echo $ONLY_THIS-$HOME"], { env: { ONLY_THIS: "set" } })

show(await new Response(env.stdout).text())

try {
  await spawn("no-such-program-anywhere")
} catch (error) {
  show(error.code)
}

const sync = spawnSync("sh", ["-c", "cat; echo err >&2; exit 2"], { input: "fed in", stderr: "pipe" })

show([sync.code, sync.signal, decode(sync.stdout), decode(sync.stderr)])
show(spawnSync("true").code)
