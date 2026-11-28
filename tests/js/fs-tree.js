import {
  copyFile,
  exists,
  lstat,
  mkdir,
  readDir,
  readText,
  realPath,
  remove,
  rename,
  setTimes,
  stat,
  writeText,
} from "nerv:fs"

// Runs in a directory made by the test: it holds `link` (a symlink to target.txt) and
// `locked.txt` (a file nobody may read).
const codeOf = async (promise) => {
  try {
    await promise
  } catch (error) {
    return error.code
  }

  return "no error"
}

const show = (value) => console.log(JSON.stringify(value))

await writeText("plain.txt", "not a directory")
await mkdir("tree")
await mkdir("tree/sub/deep/er", { recursive: true })
await mkdir("tree/sub/deep/er", { recursive: true })
show(await readDir("tree/sub/deep"))
show([
  await codeOf(mkdir("tree")),
  await codeOf(mkdir("missing/child")),
  await codeOf(mkdir("plain.txt/child", { recursive: true })),
  await codeOf(mkdir("plain.txt", { recursive: true })),
])

await writeText("target.txt", "twelve bytes")
await writeText("tree/b.txt", "b")
await writeText("tree/a.txt", "a")
await writeText("tree/sub/c.txt", "c")

show(await readDir("tree"))
show(await readDir("."))
show([await codeOf(readDir("missing")), await codeOf(readDir("target.txt"))])

const file = await stat("target.txt")

show(Object.keys(file))
show([file.size, file.isFile, file.isDirectory, file.isSymlink])
show([file.mtimeMs > 1e12, file.atimeMs > 1e12, typeof file.birthtimeMs, (file.mode & 0o170000) === 0o100000])
show((await stat("tree")).isDirectory)

const link = await lstat("link")
const through = await stat("link")

show([link.isSymlink, link.isFile, through.isSymlink, through.isFile, through.size])
show([await codeOf(stat("missing")), await codeOf(lstat("missing"))])

await setTimes("target.txt", 1_500_000_000_000, 1_600_000_000_000.5)

const touched = await stat("target.txt")

show([touched.atimeMs, touched.mtimeMs])
show([await codeOf(setTimes("missing", 0, 0)), await codeOf(setTimes("target.txt", "x", 0))])

show([await exists("target.txt"), await exists("tree"), await exists("missing"), await exists("target.txt/x")])
show(await exists("locked.txt"))

await copyFile("target.txt", "copy.txt")
await copyFile("tree/a.txt", "copy.txt")
console.log(await readText("copy.txt"))
show([await codeOf(copyFile("missing", "x")), await codeOf(copyFile("tree", "x"))])

await rename("copy.txt", "tree/moved.txt")
show([await exists("copy.txt"), await readText("tree/moved.txt")])
show([await codeOf(rename("missing", "x")), await codeOf(rename("target.txt", "tree"))])

show(await codeOf(readText("locked.txt")))
show(await codeOf(writeText("locked.txt", "x")))

const real = await realPath("tree/sub/../a.txt")

show([real.startsWith("/"), real.endsWith("/tree/a.txt"), real.includes("..")])
show((await realPath("link")).endsWith("/target.txt"))
show(await codeOf(realPath("missing")))

show(await codeOf(remove("tree")))
await remove("tree/moved.txt")
await remove("tree/sub/deep/er")
show(await exists("tree/sub/deep/er"))
await remove("link")
show([await exists("link"), await exists("target.txt")])
await remove("tree", { recursive: true })
show(await exists("tree"))
show(await codeOf(remove("tree")))
