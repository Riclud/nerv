// Workers: messages both ways, copies not shared, errors reported, and threads really apart.
const show = (value) => console.log(JSON.stringify(value))

const next = (worker) => new Promise((resolve) => worker.addEventListener("message", (event) => resolve(event.data), { once: true }))

const echo = new Worker(new URL("./workers/echo.ts", import.meta.url))

show(await next(echo))

const sent = { n: 21, text: "hi", bytes: new Uint8Array([1, 2, 3]) }

echo.postMessage(sent)
show(await next(echo))
sent.n = 100

const order = []

for (const n of [1, 2, 3]) echo.postMessage({ n, text: "x" })

for (let i = 0; i < 3; i++) order.push((await next(echo)).doubled)

show(order)

const failed = new Promise((resolve) => (echo.onerror = (event) => resolve([event.type, event.message.includes("asked to fail")])))

echo.postMessage({ n: -1 })
show(await failed)
echo.terminate()

// The main thread keeps running while a worker is busy.
const busy = new Worker(new URL("./workers/busy.js", import.meta.url))
const ticks = []
const timer = setInterval(() => ticks.push(1), 1)

busy.postMessage(3_000_000)

const total = await next(busy)

clearInterval(timer)
show([total, ticks.length > 0])

const broken = new Worker(new URL("./workers/broken.js", import.meta.url))

show(await new Promise((resolve) => (broken.onerror = (event) => resolve(event.message.includes("broke while loading")))))

const missing = new Worker("/no/such/worker.js")

show(await new Promise((resolve) => (missing.onerror = (event) => resolve(event.message.length > 0))))
show("done")
