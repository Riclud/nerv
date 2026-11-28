import { opSync } from "nerv:internal/ops"

// Node's `os`, what is known without asking the system much.

const { platform: system, arch: architecture } = opSync("process.platform")
const env = opSync("process.env")

export const EOL = system === "win32" ? "\r\n" : "\n"

export const platform = () => system

export const arch = () => architecture

export const type = () => ({ linux: "Linux", darwin: "Darwin", win32: "Windows_NT" })[system] ?? system

export const homedir = () => env.HOME ?? env.USERPROFILE ?? "/"

export const tmpdir = () => (env.TMPDIR ?? env.TMP ?? env.TEMP ?? "/tmp").replace(/(.)\/$/, "$1")

export const endianness = () => "LE"

export const networkInterfaces = () => opSync("os.networkInterfaces")

export const hostname = () => opSync("os.hostname")

export const availableParallelism = () => opSync("os.parallelism")

export const totalmem = () => opSync("os.memory")[0]

export const freemem = () => opSync("os.memory")[1]

export const uptime = () => opSync("os.uptime")

export const loadavg = () => opSync("os.loadavg")

export const release = () => opSync("os.kernel").release

export const version = () => opSync("os.kernel").version

export const machine = () => opSync("os.kernel").machine

export const userInfo = () => {
  const { uid, gid, username, homedir, shell } = opSync("os.user")

  return { uid, gid, username, homedir, shell }
}

export const devNull = system === "win32" ? "\\\\.\\nul" : "/dev/null"

export default { EOL, platform, arch, type, homedir, tmpdir, endianness, totalmem, freemem, uptime, loadavg, release, version, machine, userInfo, availableParallelism, devNull, networkInterfaces, hostname }
