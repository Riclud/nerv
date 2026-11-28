import { readText } from "nerv:fs"

// The test serves canned answers on a local port and leaves the port numbers in files:
// `port` has a server, `dead-port` has nothing listening.
const base = `http://127.0.0.1:${(await readText("port")).trim()}`
const dead = `http://127.0.0.1:${(await readText("dead-port")).trim()}`

const show = (value) => console.log(JSON.stringify(value))

const reason = async (promise) => {
  try {
    await promise
  } catch (error) {
    return error
  }

  return undefined
}

show([typeof fetch, typeof Headers, typeof Response, Object.keys(globalThis).includes("fetch")])

const text = await fetch(`${base}/text`)

show([text.status, text.statusText, text.ok, text.url === `${base}/text`])
show([text.headers.get("Content-Type"), text.headers.has("x-thing"), text.headers.get("X-THING")])
show([text.headers.get("nothing"), [...text.headers.keys()], [...text.headers.values()].length])
text.headers.forEach((value, name) => console.log(`${name}: ${value}`))
show(text.bodyUsed)
console.log(await text.text())
show(text.bodyUsed)

for (const read of ["text", "json", "bytes", "arrayBuffer"]) {
  const error = await reason(text[read]())

  show([read, error instanceof TypeError, error.message])
}

show(await (await fetch(`${base}/json`)).json())

const moved = await fetch(`${base}/redirect`)

show([moved.status, moved.url === `${base}/text`, await moved.text()])

const missing = await fetch(`${base}/missing`)

show([missing.status, missing.statusText, missing.ok, await missing.text()])

const echoed = await fetch(`${base}/echo`, {
  method: "post",
  headers: { "X-Test": "object" },
  body: "ping é",
})

console.log(await echoed.text())

const viaPairs = await fetch(`${base}/echo`, {
  method: "PUT",
  headers: [["x-test", "pairs"]],
  body: new Uint8Array([104, 105]),
})

console.log(await viaPairs.text())

const viaHeaders = await fetch(`${base}/echo`, {
  method: "PATCH",
  headers: new Headers({ "x-test": "headers" }),
})

console.log(await viaHeaders.text())

const binary = await fetch(`${base}/bytes`)

const bytes = await binary.bytes()

show([bytes instanceof Uint8Array, bytes.length, bytes[0], bytes[255]])
show((await (await fetch(`${base}/bytes`)).arrayBuffer()) instanceof ArrayBuffer)
show((await (await fetch(`${base}/bad-utf8`)).text()) === "a�b")

const refused = await reason(fetch(`${dead}/`))

show([refused instanceof TypeError, refused.message, refused.cause.code])
console.log(refused.cause.message.startsWith(`ECONNREFUSED: cannot fetch ${dead}/: `))

show((await reason(fetch("not a url"))).cause.code)
show((await reason(fetch(`${base}/`, { method: "NOT VALID" }))).cause.code)
show((await reason(fetch(`${base}/`, { body: "x" }))).message)
show((await reason(fetch(`${base}/`, { method: "POST", body: 5 }))).message)

const headers = new Headers({ "Content-Type": "a" })

headers.append("content-type", "b")
headers.append("X-Other", " spaced ")
show([headers.get("CONTENT-TYPE"), headers.get("x-other"), [...headers]])
headers.set("x-other", "set")
headers.delete("content-type")
show([[...headers], headers.has("content-type")])
show([...new Headers(new Headers([["a", "1"]]))])
show((await reason(Promise.resolve().then(() => new Headers({ "bad name": "x" })))).name)

const built = new Response("made here", { status: 201, statusText: "Made", headers: { x: "y" } })

show([built.status, built.ok, built.statusText, built.url, built.headers.get("content-type")])
show([await built.text(), new Response(null, { status: 404 }).ok, (await new Response("é").bytes()).length])
show((await reason(Promise.resolve().then(() => new Response("x", { status: 99 })))).name)
