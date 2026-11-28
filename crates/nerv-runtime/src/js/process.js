import { exit as stop } from "nerv:internal/control"
import { opSync } from "nerv:internal/ops"

// The command line arguments after the script path.
export const args = opSync("process.args")

export const execPath = opSync("process.execPath")

export const scriptPath = opSync("process.scriptPath")

// A snapshot taken when the module is first imported; changing it changes nothing outside.
export const env = opSync("process.env")

export const cwd = () => opSync("process.cwd")

// Ends the program at once, as Node does: timers, running ops and the rest of the script are
// dropped, and no catch sees it. Under nerv test it throws instead, failing that test.
export const exit = (code = 0) => stop(opSync("process.exit", code))
