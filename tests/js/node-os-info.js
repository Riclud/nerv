import os from "os"

// The numbers move, so the test checks their kind and what they must agree with.
const info = os.userInfo()

console.log(os.release() === (await import("child_process")).execFileSync("uname", ["-r"]).toString().trim())
console.log(os.machine() === (await import("child_process")).execFileSync("uname", ["-m"]).toString().trim())
console.log(os.totalmem() > os.freemem(), os.freemem() > 0, Number.isInteger(os.totalmem()))
console.log(os.uptime() > 0, os.loadavg().length, os.loadavg().every((load) => load >= 0))
console.log(typeof info.username, info.uid === process.getuid?.() || info.uid >= 0, info.homedir === os.homedir() || info.homedir.length > 0)
