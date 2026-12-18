import { Database } from "bun:sqlite"
import { mkdir, readFile, rm, writeFile } from "fs/promises"
import { tmpdir } from "os"

import { main } from "./common.ts"

const dir = `${tmpdir()}/engine-compare-${Date.now()}`

await mkdir(dir, { recursive: true })

const db = new Database(":memory:")

db.run("CREATE TABLE t (id INTEGER PRIMARY KEY, name TEXT, score REAL)")

const insert = db.query("INSERT INTO t (name, score) VALUES (?, ?)")

console.log("bun")

await main({
  dir,
  files: {
    writeText: (path, text) => writeFile(path, text),
    readText: (path) => readFile(path, "utf8"),
    remove: (path, options) => rm(path, options),
  },
  sqlite: {
    exec: (sql) => db.run(sql),
    insertOne: (name, score) => insert.run(name, score),
  },
  now: () => performance.now(),
})

db.close()
await rm(dir, { recursive: true })
