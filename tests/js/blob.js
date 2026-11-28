// Blob and File; blob.expected is what Node 26 prints.
const show = (value) => console.log(JSON.stringify(value))

const blob = new Blob(["ab", new Uint8Array([99]), new Blob(["d"]), new Uint16Array([0x4645]).buffer], { type: "Text/Plain" })

show([blob.size, blob.type, await blob.text(), [...(await blob.bytes())], String(blob)])
show([await blob.slice(1, 3).text(), blob.slice(-2).size, blob.slice(0, 2, "x/y").type])
show([[...new Uint8Array(await blob.arrayBuffer())].length, await new Response(blob.stream()).text()])
show([await new Response(blob).text(), new Response(blob).headers.get("content-type"), new Response(new Blob(["x"])).headers.get("content-type")])
show(await new Response(new Uint16Array([65, 66])).text())
show(await new Request("http://h/", { method: "POST", body: new Blob(["sent"], { type: "a/b" }) }).text())

const file = new File(["content"], "notes.txt", { type: "text/plain", lastModified: 1000 })

show([file.name, file.size, file.type, file.lastModified, file instanceof Blob, String(file), await file.text()])
show([new Blob().size, await new Blob([]).text()])
