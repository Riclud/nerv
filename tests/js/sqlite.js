import { Database, SQLiteError } from "nerv:sqlite"
import BunDatabase from "bun:sqlite"

// SQLite in bun:sqlite's shape; the file database lives in the working directory.
const show = (value) => console.log(JSON.stringify(value))

const failure = (call) => {
  try {
    call()
  } catch (error) {
    return [error.name, error.code, error instanceof SQLiteError]
  }

  return "no error"
}

show(BunDatabase === Database)

const db = new Database(":memory:")

db.run(`
  CREATE TABLE files (id INTEGER PRIMARY KEY, name TEXT NOT NULL UNIQUE, size INTEGER, score REAL, data BLOB);
  CREATE INDEX files_size ON files (size);
`)

const insert = db.query("INSERT INTO files (name, size, score, data) VALUES ($name, $size, $score, $data)")

show(insert.run({ $name: "a.txt", $size: 10, $score: 1.5, $data: new Uint8Array([1, 2]) }))
show(insert.run({ name: "b.txt", size: 20, score: null, data: null }))
show(db.run("INSERT INTO files (name, size) VALUES (?, ?)", "c.txt", 30))
show(db.run("INSERT INTO files (name, size) VALUES (?, ?)", ["d.txt", true]))
show(db.query("INSERT INTO files (name, size) VALUES (?, ?)") === db.query("INSERT INTO files (name, size) VALUES (?, ?)"))

const all = db.query("SELECT id, name, size, score FROM files ORDER BY id").all()

show(all)
show(db.query("SELECT name FROM files WHERE size > ? ORDER BY size").values(15))
show(db.query("SELECT * FROM files WHERE name = ?").get("a.txt"))
show(db.query("SELECT * FROM files WHERE name = ?").get("none"))
show(db.query("SELECT count(*) AS n, sum(size) AS total FROM files").get())
show(db.query("SELECT id, name FROM files").columnNames)
show([...db.query("SELECT name FROM files WHERE id <= 2 ORDER BY id")].map((row) => row.name))

const blob = db.query("SELECT data FROM files WHERE name = 'a.txt'").get().data

show([blob instanceof Uint8Array, [...blob]])
show(db.query("SELECT 9007199254740991 AS big, 1.25 AS real, 'é' AS text, NULL AS empty").get())

show(failure(() => insert.run({ $name: "a.txt", $size: 1, $score: 0, $data: null })))
show(failure(() => db.query("SELECT * FROM nowhere")))
show(failure(() => db.query("SELECT ?").get({ $missing: 1 })))
show(failure(() => db.query("SELECT ?").get(() => 1)))

// Transactions commit when the function returns and roll back when it throws; nested
// ones are savepoints.
const addMany = db.transaction((names) => {
  for (const name of names) db.run("INSERT INTO files (name) VALUES (?)", name)

  return names.length
})

show([addMany(["t1", "t2"]), db.inTransaction])

const broken = db.transaction(() => {
  db.run("INSERT INTO files (name) VALUES (?)", "lost")
  throw new Error("undo")
})

show(failure(broken))

const outer = db.transaction(() => {
  db.run("INSERT INTO files (name) VALUES (?)", "kept")

  try {
    db.transaction(() => {
      db.run("INSERT INTO files (name) VALUES (?)", "inner lost")
      throw new Error("inner")
    })()
  } catch {
    // The inner savepoint rolled back; the outer transaction goes on.
  }

  return db.inTransaction
})

show(outer.immediate())
show(db.query("SELECT name FROM files WHERE name IN ('t1', 't2', 'lost', 'kept', 'inner lost') ORDER BY name").values().flat())

// A file database, opened again read-only.
{
  using file = new Database("store.db")

  file.run("CREATE TABLE kv (k TEXT PRIMARY KEY, v TEXT)")
  file.run("INSERT INTO kv VALUES (?, ?)", "hello", "world")
}

const readonly = new Database("store.db", { readonly: true })

show(readonly.query("SELECT v FROM kv WHERE k = ?").get("hello"))
show(failure(() => readonly.run("INSERT INTO kv VALUES (?, ?)", "x", "y")))
readonly.close()
show(failure(() => readonly.query("SELECT 1")))
show(failure(() => new Database("missing/dir/x.db")))
show(failure(() => new Database("absent.db", { create: false })))

// Many rows in one op: prepared once, run in one transaction.
const bulk = db.query("INSERT INTO files (name) VALUES (?)")
const many = bulk.runMany([["m1"], ["m2"], ["m3"]])

show([many.changes, db.query("SELECT count(*) AS n FROM files WHERE name LIKE 'm%'").get().n])
show(failure(() => bulk.runMany([["m4"], ["a.txt"]])))
show(db.query("SELECT count(*) AS n FROM files WHERE name = 'm4'").get().n)
show(db.runMany("INSERT INTO files (name) VALUES (?)", [["n1"], ["n2"]]).changes)
