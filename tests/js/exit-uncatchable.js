import { readText } from "nerv:fs"
import { exit } from "nerv:process"

setTimeout(() => console.log("a timer never fires"), 10)
void readText(import.meta.url.slice("file://".length)).then(() => console.log("a read never settles"))

const work = async () => {
  await null

  try {
    exit(-1)
  } catch {
    console.log("catch never runs")
  } finally {
    console.log("finally never runs")
  }

  console.log("the rest never runs")
}

void work().catch(() => console.log("the promise never rejects"))
Promise.resolve().then(() => console.log("a later microtask never runs"))
console.log("before the exit")
