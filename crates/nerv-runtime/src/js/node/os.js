import { opSync } from "nerv:internal/ops"

// Node's `os`, what is known without asking the system much.

const { platform: system, arch: machine } = opSync("process.platform")
const env = opSync("process.env")

export const EOL = system === "win32" ? "\r\n" : "\n"

export const platform = () => system

export const arch = () => machine

export const type = () => ({ linux: "Linux", darwin: "Darwin", win32: "Windows_NT" })[system] ?? system

export const homedir = () => env.HOME ?? env.USERPROFILE ?? "/"

export const tmpdir = () => (env.TMPDIR ?? env.TMP ?? env.TEMP ?? "/tmp").replace(/(.)\/$/, "$1")

export const endianness = () => "LE"

export const networkInterfaces = () => opSync("os.networkInterfaces")

export const hostname = () => opSync("os.hostname")

export const availableParallelism = () => opSync("os.parallelism")

export const devNull = system === "win32" ? "\\\\.\\nul" : "/dev/null"

export default { EOL, platform, arch, type, homedir, tmpdir, endianness, availableParallelism, devNull, networkInterfaces, hostname }
