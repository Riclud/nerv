import { cpSync, existsSync, globSync, lstatSync, mkdirSync, mkdtempSync, readFileSync, readlinkSync, rmSync, symlinkSync, writeFileSync } from "fs"
import { cp, readlink, symlink } from "fs/promises"
import { tmpdir } from "os"
import { join, relative } from "path"

// Copies, links and globs in a scratch directory; paths print relative to it.
const root = mkdtempSync(join(tmpdir(), "nerv-cp-"))
const at = (...parts) => join(root, ...parts)
const attempt = (name, run) => {
  try {
    run()
    console.log(name, "ok")
  } catch (error) {
    console.log(name, error.code)
  }
}

mkdirSync(at("src/sub/deep"), { recursive: true })
writeFileSync(at("src/a.txt"), "a")
writeFileSync(at("src/sub/b.txt"), "b")
writeFileSync(at("src/sub/deep/c.md"), "c")
symlinkSync("a.txt", at("src/link"))

attempt("dir without recursive", () => cpSync(at("src"), at("out0")))
attempt("missing", () => cpSync(at("nope"), at("out1")))
attempt("into itself", () => cpSync(at("src"), at("src/sub/copy"), { recursive: true }))

cpSync(at("src"), at("out"), { recursive: true, verbatimSymlinks: true })
console.log(readFileSync(at("out/sub/deep/c.md"), "utf8"))
console.log(readlinkSync(at("out/link")))
console.log(lstatSync(at("out/link")).isSymbolicLink())

cpSync(at("src"), at("out2"), { recursive: true, filter: (from) => !from.endsWith(".md") })
console.log(existsSync(at("out2/sub/b.txt")))
console.log(existsSync(at("out2/sub/deep/c.md")))

writeFileSync(at("keep.txt"), "old")
cpSync(at("src/a.txt"), at("keep.txt"), { force: false })
console.log(readFileSync(at("keep.txt"), "utf8"))
attempt("exists", () => cpSync(at("src/a.txt"), at("keep.txt"), { force: false, errorOnExist: true }))
cpSync(at("src/a.txt"), at("keep.txt"))
console.log(readFileSync(at("keep.txt"), "utf8"))

await cp(at("src/sub"), at("viaPromise"), { recursive: true })
console.log(readFileSync(at("viaPromise/b.txt"), "utf8"))
await symlink("b.txt", at("viaPromise/l"))
console.log(await readlink(at("viaPromise/l")))

console.log(globSync("src/*.txt", { cwd: root }).sort())
console.log(globSync("src/**/*.md", { cwd: root }).sort())
console.log(globSync(["src/*/b.txt", "out/*.txt"], { cwd: root }).sort())
console.log(globSync(join(root, "src/s?b")).map((path) => relative(root, path)).sort())

rmSync(root, { recursive: true })
