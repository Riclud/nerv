import { createInterface } from "readline"

// Lines from standard input: events, the last line without a newline, and the close.
const lines = createInterface({ input: process.stdin })

lines.on("line", (line) => console.log("line", JSON.stringify(line)))
lines.on("close", () => console.log("close"))
