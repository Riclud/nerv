import { readText } from "nerv:fs"

// The test serves on a local port and writes it to `port`. `/hang` never answers, `/ok`
// answers at once, and `/never` must not be asked for at all.
const base = `http://127.0.0.1:${(await readText("port")).trim()}`
const show = (value) => console.log(JSON.stringify(value))

const failure = async (promise) => {
  try {
    await promise
  } catch (error) {
    return error
  }

  return "did not fail"
}

const started = performance.now()
const named = (error) => [error.name, error.message, error instanceof DOMException]

// Aborted before the call: no request is made.
const early = AbortSignal.abort()

show(named(await failure(fetch(`${base}/never`, { signal: early }))))
show((await failure(fetch(`${base}/never`, { signal: early }))) === early.reason)

const mine = new Error("mine")
const custom = AbortSignal.abort(mine)

show((await failure(fetch(`${base}/never`, { signal: custom }))) === mine)

// Aborted in flight: it rejects at once with the reason, and the connection is closed.
const controller = new AbortController()
const hanging = fetch(`${base}/hang`, { signal: controller.signal })

setTimeout(() => controller.abort(), 100)
show(named(await failure(hanging)))

const reason = new Error("stop that")
const reasoned = new AbortController()
const second = failure(fetch(`${base}/hang`, { signal: reasoned.signal }))

setTimeout(() => reasoned.abort(reason), 50)
show((await second) === reason)

// A timeout signal, and any of several.
show(named(await failure(fetch(`${base}/hang`, { signal: AbortSignal.timeout(100) }))))

const other = new AbortController()
const either = AbortSignal.any([AbortSignal.timeout(5000), other.signal])
const third = failure(fetch(`${base}/hang`, { signal: either }))

setTimeout(() => other.abort("any"), 50)
show(await third)

// By now the server has seen all four connections close, while this script still runs.
await new Promise((resolve) => setTimeout(resolve, 200))
show(await (await fetch(`${base}/hung`)).text())

// An abort after the headers stops the reading of the body.
const late = new AbortController()
const answered = await fetch(`${base}/ok`, { signal: late.signal })

late.abort()
show([answered.status, named(await failure(answered.text()))])

// Once the body is read, there is nothing left to stop.
const finished = new AbortController()
const read = await (await fetch(`${base}/ok`, { signal: finished.signal })).text()

finished.abort()
show(read)

// The listener of a finished request is gone.
const spent = new AbortController()
let listeners = 0

spent.signal.addEventListener = new Proxy(spent.signal.addEventListener, {
  apply: (target, self, args) => {
    listeners += 1

    return Reflect.apply(target, self, args)
  },
})
await fetch(`${base}/ok`, { signal: spent.signal })
show(listeners)

show((await failure(fetch(`${base}/ok`, { signal: {} }))).message)
show((await (await fetch(`${base}/ok`, { signal: null })).text()))
show((await (await fetch(`${base}/ok`, { signal: undefined })).text()))
show(performance.now() - started < 1500)
