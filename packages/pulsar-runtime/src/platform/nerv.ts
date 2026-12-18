import * as fs from "nerv:fs"
import { cwd, env, spawn } from "nerv:process"
import { dirname, join } from "path"
import { computePaths, currentAppId } from "./compute-paths.ts"
import type { AppPaths, FsEncoding, FileStat, Platform } from "../platform.ts"

const home = (): string => {
  return env.HOME ?? env.USERPROFILE ?? "/"
}

const ALPHABET = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/"

const toBase64 = (bytes: Uint8Array): string => {
  let out = ""

  for (let index = 0; index < bytes.length; index += 3) {
    const a = bytes[index]!
    const b = bytes[index + 1]
    const c = bytes[index + 2]

    out += ALPHABET[a >> 2]
    out += ALPHABET[((a & 3) << 4) | ((b ?? 0) >> 4)]
    out += b === undefined ? "=" : ALPHABET[((b & 15) << 2) | ((c ?? 0) >> 6)]
    out += c === undefined ? "=" : ALPHABET[c & 63]
  }

  return out
}

const fromBase64 = (text: string): Uint8Array => {
  const clean = text.replace(/[^A-Za-z0-9+/]/g, "")
  const out = new Uint8Array(Math.floor((clean.length * 3) / 4))

  let written = 0
  let bits = 0
  let value = 0

  for (const char of clean) {
    value = (value << 6) | ALPHABET.indexOf(char)
    bits += 6

    if (bits < 8) continue

    bits -= 8
    out[written++] = (value >> bits) & 0xff
  }

  return out.subarray(0, written)
}

const run = async (command: string, args: string[]): Promise<boolean> => {
  try {
    const child = await spawn(command, args, { stdin: "ignore", stdout: "ignore", stderr: "ignore" })

    return (await child.exited) === 0
  } catch {
    return false
  }
}

const moveToTrash = async (path: string): Promise<boolean> => {
  if (process.platform === "darwin")
    return run("osascript", ["-e", `tell application "Finder" to delete POSIX file ${JSON.stringify(path)}`])

  if (process.platform === "win32") {
    const escaped = path.replace(/'/g, "''")

    return run("powershell", [
      "-NoProfile",
      "-Command",
      `Add-Type -AssemblyName Microsoft.VisualBasic; [Microsoft.VisualBasic.FileIO.FileSystem]::DeleteFile('${escaped}','OnlyErrorDialogs','SendToRecycleBin')`,
    ])
  }

  if (await run("gio", ["trash", path])) return true

  return run("trash-put", [path])
}

const opener = (url: string): { cmd: string; args: string[] } => {
  if (process.platform === "win32") return { cmd: "cmd", args: ["/c", "start", "", url] }
  if (process.platform === "darwin") return { cmd: "open", args: [url] }

  return { cmd: "xdg-open", args: [url] }
}

const ensured = new Map<string, Promise<AppPaths>>()

/** Drop the memoized paths, so tests can isolate their environment. */
export const resetAppPaths = (): void => {
  ensured.clear()
}

const ensurePaths = async (id: string): Promise<AppPaths> => {
  const paths = computePaths(id, process.platform, home(), env)

  await Promise.all([
    fs.mkdir(paths.data, { recursive: true }),
    fs.mkdir(paths.config, { recursive: true }),
    fs.mkdir(paths.cache, { recursive: true }),
  ])

  return paths
}

export const appPaths = (): Promise<AppPaths> => {
  const id = currentAppId()
  const cached = ensured.get(id)

  if (cached) return cached

  const pending = ensurePaths(id).catch((error: unknown) => {
    ensured.delete(id)

    throw error
  })

  ensured.set(id, pending)

  return pending
}

const copy = async (from: string, to: string, recursive: boolean): Promise<boolean> => {
  const pairs: [string, string][] = []

  const collect = async (src: string, dst: string): Promise<boolean> => {
    const info = await fs.stat(src)

    if (info.isDirectory) {
      if (!recursive) return false

      for (const entry of await fs.readDir(src)) {
        if (!(await collect(join(src, entry.name), join(dst, entry.name)))) return false
      }

      return true
    }

    await fs.mkdir(dirname(dst), { recursive: true })
    pairs.push([src, dst])

    return true
  }

  if (!(await collect(from, to))) return false

  await fs.copyMany(pairs)

  return true
}

let atomicWrites = 0

/** Platform backed by nerv itself: files through `nerv:fs`, programs through `nerv:process`. */
export const createNervPlatform = (): Platform => {
  return {
    name: "nerv",
    kind: "desktop",
    os: process.platform,

    env: (name) => env[name],
    cwd: () => cwd(),
    appId: () => currentAppId(),
    paths: () => appPaths(),

    readFile: async (path, encoding: FsEncoding = "utf8") => {
      if (encoding === "base64") return toBase64(await fs.readBytes(path))

      return fs.readText(path)
    },

    writeFile: async (path, content, encoding: FsEncoding = "utf8") => {
      await fs.mkdir(dirname(path), { recursive: true })

      if (encoding === "base64") await fs.writeBytes(path, fromBase64(content))
      else await fs.writeText(path, content)

      return true
    },

    writeFileAtomic: async (path, content, encoding: FsEncoding = "utf8") => {
      await fs.mkdir(dirname(path), { recursive: true })

      const temporary = `${path}.${process.pid}.${++atomicWrites}.tmp`

      try {
        const file = await fs.open(temporary, { write: true, create: true, truncate: true })

        try {
          await file.write(encoding === "base64" ? fromBase64(content) : content)
          await file.sync()
        } finally {
          await file.close()
        }

        await fs.rename(temporary, path)
      } catch (error) {
        await fs.remove(temporary, { recursive: false }).catch(() => {})

        throw error
      }

      return true
    },

    appendFile: async (path, content, encoding: FsEncoding = "utf8") => {
      if (encoding === "base64") return appendBytes(path, fromBase64(content))

      await fs.appendText(path, content)

      return true
    },

    appendBytes: async (path, bytes) => appendBytes(path, bytes),

    listDir: async (path = ".") => {
      return (await fs.readDir(path)).map((entry) => (entry.isDirectory ? entry.name + "/" : entry.name))
    },

    exists: async (path) => fs.exists(path),

    stat: async (path): Promise<FileStat> => {
      const value = await fs.stat(path)

      return {
        size: value.size,
        isFile: value.isFile,
        isDirectory: value.isDirectory,
        mtimeMs: value.mtimeMs,
        createdAtMs: value.birthtimeMs,
      }
    },

    mkdir: async (path, recursive = true) => {
      await fs.mkdir(path, { recursive })

      return true
    },

    remove: async (path, recursive = false) => {
      try {
        await fs.remove(path, { recursive })
      } catch (error) {
        if (!(await fs.exists(path))) return true

        throw error
      }

      return true
    },

    rename: async (from, to) => {
      await fs.mkdir(dirname(to), { recursive: true })
      await fs.rename(from, to)

      return true
    },

    copy,

    moveToTrash,

    openUrl: async (url) => {
      const { cmd, args } = opener(url)

      return run(cmd, args)
    },
  }
}

const appendBytes = async (path: string, bytes: Uint8Array): Promise<boolean> => {
  const file = await fs.open(path, { write: true, create: true, append: true })

  try {
    await file.write(bytes)
  } finally {
    await file.close()
  }

  return true
}
