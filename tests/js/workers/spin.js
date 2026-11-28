import { appendFileSync } from "node:fs"

// Never ends by itself: it beats into a file until it is stopped.
postMessage("spinning")

for (;;) appendFileSync("beats.txt", ".")
