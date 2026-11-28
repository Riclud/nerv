import { readText } from "nerv:fs"

// The test writes into this pipe only after a while; until then the read cannot finish.
const fifo = decodeURIComponent(import.meta.url.slice("file://".length).replace(/[^/]+$/, "fs/fifo"))

setTimeout(() => console.log("timer ran while the read waited"), 20)

console.log("read:", (await readText(fifo)).trim())
