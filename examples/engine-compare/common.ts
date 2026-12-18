// The workloads and their report, with everything that touches the system injected,
// so the same code runs on nerv and on Bun: batched calls are measured only where a
// runtime has them.

export type Files = {
  writeText: (path: string, text: string) => Promise<unknown>
  readText: (path: string) => Promise<unknown>
  remove: (path: string, options?: { recursive?: boolean }) => Promise<unknown>
  writeMany?: (entries: [string, string][]) => Promise<unknown>
  readMany?: (paths: string[]) => Promise<unknown>
  removeMany?: (paths: string[], options?: { recursive?: boolean }) => Promise<unknown>
}

export type Sqlite = {
  exec: (sql: string) => unknown
  insertOne: (name: string, score: number) => unknown
  insertMany?: (rows: [string, number][]) => unknown
}

export type Deps = {
  dir: string
  files: Files
  sqlite: Sqlite
  now: () => number
}

const FILES = 1000
const ROWS = 20_000

const pad = (label: string) => label.padEnd(22)

export const main = async ({ dir, files, sqlite, now }: Deps): Promise<void> => {
  const time = async (label: string, work: () => unknown): Promise<void> => {
    const started = now()

    await work()

    console.log(`${pad(label)}${(now() - started).toFixed(1)} ms`)
  }

  const paths = Array.from({ length: FILES }, (_, index) => `${dir}/f${index}.txt`)
  const payload = "x".repeat(64)
  const rows: [string, number][] = Array.from({ length: ROWS }, (_, index) => [`name${index}`, index * 0.5])

  await files.writeText(`${dir}/.keep`, "")

  await time("write, one by one", async () => {
    for (const path of paths) await files.writeText(path, payload)
  })

  if (files.writeMany) await time("writeMany", () => files.writeMany!(paths.map((path) => [path, payload])))

  await time("read, one by one", async () => {
    for (const path of paths) await files.readText(path)
  })

  if (files.readMany) await time("readMany", () => files.readMany!(paths))

  await time("remove, one by one", async () => {
    for (const path of paths) await files.remove(path)
  })

  if (files.removeMany) {
    for (const path of paths) await files.writeText(path, payload)

    await time("removeMany", () => files.removeMany!(paths))
  }

  sqlite.exec("DELETE FROM t")

  await time("insert, one by one", () => {
    for (const [name, score] of rows) sqlite.insertOne(name, score)
  })

  sqlite.exec("DELETE FROM t")

  if (sqlite.insertMany) await time("insertMany", () => sqlite.insertMany!(rows))
}
