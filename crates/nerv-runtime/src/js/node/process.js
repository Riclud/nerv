import { process } from "nerv:internal/node-process"

// Node's `process` module is the global object itself.
export const { argv, env, cwd, exit, nextTick, hrtime, kill, platform, arch, pid, version, versions, stdout, stderr, execPath } = process

export default process
