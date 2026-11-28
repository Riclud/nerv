import Bun, { spawnSync, write, file } from "bun"

// The "bun" module has the members of the Bun global.
console.log(Bun === globalThis.Bun || Bun.spawnSync === globalThis.Bun.spawnSync)
console.log(spawnSync === Bun.spawnSync, write === Bun.write, file === Bun.file)
console.log(spawnSync(["echo", "hi"]).stdout.toString())
