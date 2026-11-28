// The walk, the hashing pool and the report, with everything that touches the system
// injected, so the same logic runs on nerv and on Bun.

export type Entry = {
  name: string
  isFile: boolean
  isDirectory: boolean
}

export type Deps = {
  readDir: (path: string) => Promise<Entry[]>
  stat: (path: string) => Promise<{ size: number }>
  sha256File: (path: string) => Promise<string>
  now: () => number
}

export type Hashed = {
  path: string
  hash: string
  size: number
}

const CONCURRENCY = 8

const USAGE = "usage: hash-tree <directory>"

// Relative paths of the regular files under `root`. A symlink is neither a file nor a
// directory here, so it is skipped and never followed.
export const walk = async (root: string, deps: Deps): Promise<string[]> => {
  const files: string[] = []
  const pending = [""]

  while (pending.length > 0) {
    const dir = pending.pop() as string
    const entries = await deps.readDir(dir === "" ? root : `${root}/${dir}`)

    for (const entry of entries) {
      const path = dir === "" ? entry.name : `${dir}/${entry.name}`

      if (entry.isDirectory) pending.push(path)
      if (entry.isFile) files.push(path)
    }
  }

  return files
}

// Runs `work` over `items` with at most `limit` in flight; results keep the order of items.
export const pool = async <T, R>(
  items: T[],
  limit: number,
  work: (item: T) => Promise<R>,
): Promise<R[]> => {
  const results: R[] = new Array(items.length)
  let next = 0

  const worker = async (): Promise<void> => {
    while (next < items.length) {
      const index = next++

      results[index] = await work(items[index] as T)
    }
  }

  const workers = Array.from({ length: Math.min(limit, items.length) }, worker)

  await Promise.all(workers)

  return results
}

export const hashTree = async (root: string, deps: Deps): Promise<Hashed[]> => {
  const files = await walk(root, deps)

  const hashed = await pool(files, CONCURRENCY, async (path): Promise<Hashed> => {
    const full = `${root}/${path}`
    const [info, hash] = await Promise.all([deps.stat(full), deps.sha256File(full)])

    return { path, hash, size: info.size }
  })

  return hashed.sort((left, right) => (left.path < right.path ? -1 : left.path > right.path ? 1 : 0))
}

// Prints the report and returns the exit code.
export const main = async (args: string[], deps: Deps): Promise<number> => {
  const [directory] = args

  if (directory === undefined || args.length > 1) {
    console.error(USAGE)

    return 2
  }

  const root = directory.replace(/\/+$/, "") || "/"
  const started = deps.now()
  const hashed = await hashTree(root, deps)
  const bytes = hashed.reduce((sum, file) => sum + file.size, 0)

  if (hashed.length > 0) {
    console.log(hashed.map((file) => `${file.hash}  ${file.path}`).join("\n"))
  }

  console.error(`${hashed.length} files, ${bytes} bytes, ${deps.now() - started} ms`)

  return 0
}
