import { readdir, stat } from "fs/promises"

import { main } from "./common.ts"

declare const Bun: {
  argv: string[]
  file: (path: string) => { stream: () => AsyncIterable<Uint8Array> }
  CryptoHasher: new (algorithm: "sha256") => {
    update: (data: Uint8Array) => unknown
    digest: (encoding: "hex") => string
  }
}

const sha256File = async (path: string): Promise<string> => {
  const hasher = new Bun.CryptoHasher("sha256")

  for await (const chunk of Bun.file(path).stream()) hasher.update(chunk)

  return hasher.digest("hex")
}

const code = await main(Bun.argv.slice(2), {
  readDir: async (path) => {
    const entries = await readdir(path, { withFileTypes: true })

    return entries.map((entry) => ({
      name: entry.name,
      isFile: entry.isFile(),
      isDirectory: entry.isDirectory(),
    }))
  },
  stat,
  sha256File,
  now: Date.now,
})

if (code !== 0) process.exit(code)
