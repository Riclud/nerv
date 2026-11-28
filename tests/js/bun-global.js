// Bun's global, as far as code written for Bun uses it; runs in a fresh directory.
// bun-global.expected is what Bun 1.3 prints.
const show = (value) => console.log(JSON.stringify(value))

show([typeof Bun.version, Bun.argv.length >= 2, Bun.argv[1].endsWith("bun-global.js"), Bun.env === process.env, Bun.main === Bun.argv[1]])

show(await Bun.write("a.txt", "hello"))
show(await Bun.write(Bun.file("b.bin"), new Uint8Array([1, 2, 3])))
show(await Bun.write("c.txt", new Blob(["from a blob"])))
show(await Bun.write("d.txt", new Response("from a response")))
show(await Bun.write("e.txt", Bun.file("a.txt")))

const file = Bun.file("a.txt")

show([file.name, file.size, file.type, await file.exists(), await file.text(), typeof file.lastModified])
show([Bun.file("b.bin").type, [...(await Bun.file("b.bin").bytes())], await Bun.file("e.txt").text(), await Bun.file("nope").exists(), Bun.file("nope").size])
show(await Bun.file("d.txt").text())
await Bun.write("j.json", JSON.stringify({ ok: [1] }))
show(await Bun.file("j.json").json())

const pieces = []

for await (const piece of Bun.file("c.txt").stream()) pieces.push(new TextDecoder().decode(piece))

show(pieces)

const hasher = new Bun.CryptoHasher("sha256")

hasher.update("hel")
hasher.update(new TextEncoder().encode("lo"))
show(hasher.digest("hex"))
show(new Bun.CryptoHasher("sha1").update("abc").digest() instanceof Uint8Array)

const proc = Bun.spawn(["cat"], { stdin: new Blob(["piped through cat"]), stdout: "pipe" })

show([await new Response(proc.stdout).text(), await proc.exited, typeof proc.pid])

const failing = Bun.spawn({ cmd: ["sh", "-c", "exit 4"], stdout: "ignore" })

show([failing.stdout, await failing.exited, failing.exitCode])

const sync = Bun.spawnSync(["sh", "-c", "echo out; echo err >&2; exit 1"], { stdout: "pipe", stderr: "pipe" })

show([sync.exitCode, sync.success, sync.stdout.toString(), sync.stderr.toString().trim()])
show(Bun.spawnSync(["cat"], { stdin: new Blob(["fed"]) }).stdout.toString())

const started = performance.now()

await Bun.sleep(20)
show(performance.now() - started >= 15)
await Bun.file("a.txt").delete()
show(await Bun.file("a.txt").exists())
