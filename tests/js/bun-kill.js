import { spawn } from "child_process"

// kill() sends its signal before it returns: the program is gone even though this one exits
// the moment it has called it. The pid goes to the output for the test to look at.
const child = spawn("sleep", ["30"], { stdio: ["ignore", "ignore", "ignore"] })

await new Promise((resolve) => setTimeout(resolve, 100))
console.log(child.pid)
child.kill()
process.exit(0)
