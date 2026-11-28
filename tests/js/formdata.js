// FormData and form bodies; formdata.expected is what Node 26 prints.
const show = (value) => console.log(JSON.stringify(value))

const form = new FormData()

form.append("name", "Ann")
form.append("tag", "a")
form.append("tag", "b")
form.append("file", new Blob(["file body ✓"], { type: "text/plain" }), "notes.txt")
form.append("blob", new Blob([new Uint8Array([0, 255, 13, 10])]))
form.set("name", "Bea")
show([[...form.keys()], form.get("name"), form.getAll("tag"), form.has("file"), form.get("none"), String(form)])

const file = form.get("file")

show([file instanceof File, file.name, file.type, await file.text(), form.get("blob").name])

const sent = new Response(form)
const type = sent.headers.get("content-type")

show(/^multipart\/form-data; boundary=/.test(type))

const back = await sent.formData()

show([...back].map(([name, value]) => [name, typeof value === "string" ? value : [value.name, value.type, value.size]]))
show([...new Uint8Array(await back.get("blob").arrayBuffer())])
show(await back.get("file").text())

const encoded = new Response(new URLSearchParams({ a: "1 2", b: "é&" }))

const copy = encoded.clone()

show([encoded.headers.get("content-type"), await copy.text(), await encoded.text(), copy.headers.get("content-type")])

const streamed = new Response(ReadableStream.from([new TextEncoder().encode("st"), new TextEncoder().encode("ream")]))
const twin = streamed.clone()

show([await streamed.text(), await twin.text(), await new Request("http://h/", { method: "POST", body: "req" }).clone().text()])
show(await Promise.resolve().then(() => { const used = new Response("u"); return used.text().then(() => used.clone()) }).catch((error) => error.name))

const fromText = await new Response("x=1&y=two+words&x=3", { headers: { "content-type": "application/x-www-form-urlencoded" } }).formData()

show([fromText.getAll("x"), fromText.get("y")])
show(await new Response("plain").formData().catch((error) => error.name))

form.delete("tag")
show([...form.keys()])
