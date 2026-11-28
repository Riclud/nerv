import { spawn, spawnSync, which } from "bun"

// Bun.which and the `stdio` array of Bun.spawn.
console.log(which("sh")?.endsWith("/sh"), which("no-such-program-here"), which("/bin/sh"), which("sh", { PATH: "/nonexistent" }))

const out = spawn(["sh", "-c", "echo to-out; echo to-err >&2"], { stdio: ["ignore", "pipe", "pipe"] })

console.log(JSON.stringify(await new Response(out.stdout).text()), JSON.stringify(await new Response(out.stderr).text()))
console.log(await out.exited)

// "inherit" shows in this program's own output.
const inherited = spawn(["echo", "inherited"], { stdio: ["inherit", "inherit", "inherit"] })

console.log(await inherited.exited)

const sync = spawnSync(["sh", "-c", "echo sync; exit 3"], { stdio: ["ignore", "pipe", "pipe"] })

console.log(sync.exitCode, JSON.stringify(sync.stdout.toString()))
