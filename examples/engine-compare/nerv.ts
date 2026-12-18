import { mkdir, readMany, readText, remove, removeMany, writeMany, writeText } from "nerv:fs"
import { Database } from "nerv:sqlite"
import { env } from "nerv:process"

import { main } from "./common.ts"

const dir = `${env.TMPDIR ?? "/tmp"}/engine-compare-${Date.now()}`

await mkdir(dir, { recursive: true })

const db = new Database(":memory:")

db.exec("CREATE TABLE t (id INTEGER PRIMARY KEY, name TEXT, score REAL)")

const insert = db.query("INSERT INTO t (name, score) VALUES (?, ?)")

console.log("nerv")

await main({
  dir,
  files: { writeText, readText, remove, writeMany, readMany, removeMany },
  sqlite: {
    exec: (sql) => db.exec(sql),
    insertOne: (name, score) => insert.run(name, score),
    insertMany: (rows) => insert.runMany(rows),
  },
  now: () => performance.now(),
})

db.close()
await remove(dir, { recursive: true })
