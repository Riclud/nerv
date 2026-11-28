import { statSync } from "node:fs"

// terminate() stops a worker in the middle of a loop that never yields; runs in a fresh
// directory, where the worker beats into beats.txt.
const show = (value) => console.log(JSON.stringify(value))
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms))

const spinner = new Worker(`${import.meta.dirname}/workers/spin.js`)

show(await new Promise((resolve) => (spinner.onmessage = (event) => resolve(event.data))))
await sleep(100)
spinner.terminate()
await sleep(100)

const before = statSync("beats.txt").size

await sleep(300)
show([before > 0, statSync("beats.txt").size === before])
