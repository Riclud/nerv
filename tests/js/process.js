import { args, cwd, env, execPath, exit, scriptPath } from "nerv:process"

console.log(args)
console.log(execPath.endsWith("/nerv"), scriptPath.endsWith("/tests/js/process.js"))
console.log(env.NERV_TEST_VALUE, typeof env.PATH, env.NERV_TEST_MISSING)
console.log(cwd())

try {
  exit("no")
} catch (error) {
  console.log(error.code)
}

setTimeout(() => console.log("never printed"), 50)

console.log("exiting")
exit(Number(args[0] ?? 3))
console.log("never printed")
