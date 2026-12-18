import { copyMany, exists, mkdir, readMany, readText, removeMany, writeMany } from "nerv:fs"

const show = (value) => console.log(JSON.stringify(value))

const codeOf = async (promise) => {
  try {
    await promise
  } catch (error) {
    return error.code
  }

  return "no error"
}

await mkdir("many", { recursive: true })
await writeMany([
  ["many/a.txt", "a"],
  ["many/b.txt", new TextEncoder().encode("bb")],
])

const read = await readMany(["many/a.txt", "many/b.txt"])

show(read.map((bytes) => new TextDecoder().decode(bytes)))
show(await codeOf(readMany(["many/a.txt", "missing.txt"])))

await copyMany([
  ["many/a.txt", "many/a2.txt"],
  ["many/b.txt", "many/b2.txt"],
])
show([await readText("many/a2.txt"), await readText("many/b2.txt")])

await removeMany(["many/a.txt", "many/b.txt", "many/a2.txt", "many/b2.txt"])
show([await exists("many/a.txt"), await exists("many/b2.txt")])

await removeMany(["many"], { recursive: true })
show(await exists("many"))
