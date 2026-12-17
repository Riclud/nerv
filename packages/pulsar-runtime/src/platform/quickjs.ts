import type { AppPaths, FsEncoding, FileStat, Platform } from "../platform.ts"

declare const __pulsarPlatformInfo: () => string
declare const __pulsarPaths: () => string
declare const __pulsarEnv: (name: string) => string | undefined
declare const __pulsarReadFile: (path: string, encoding: string) => Promise<string>
declare const __pulsarWriteFile: (path: string, content: string, encoding: string) => Promise<boolean>
declare const __pulsarWriteFileAtomic: (path: string, content: string, encoding: string) => Promise<boolean>
declare const __pulsarAppendFile: (path: string, content: string, encoding: string) => Promise<boolean>
declare const __pulsarAppendBytes: (path: string, bytes: ArrayBuffer) => Promise<boolean>
declare const __pulsarListDir: (path: string) => Promise<string[]>
declare const __pulsarExists: (path: string) => boolean
declare const __pulsarStat: (path: string) => string
declare const __pulsarMkdir: (path: string, recursive: boolean) => boolean
declare const __pulsarRemove: (path: string, recursive: boolean) => Promise<boolean>
declare const __pulsarRename: (from: string, to: string) => boolean
declare const __pulsarCopy: (from: string, to: string, recursive: boolean) => Promise<boolean>
declare const __pulsarMoveToTrash: (path: string) => Promise<boolean>
declare const __pulsarOpenUrl: (url: string) => boolean

interface PlatformInfo {
  name: string
  kind: "desktop" | "mobile"
  os: string
  appId: string
  cwd: string
}

const requireWrite = (written: boolean, path: string): boolean => {
  if (!written) throw new Error(`cannot write the file: ${path}`)

  return true
}

const requireDone = (done: boolean, action: string, path: string): boolean => {
  if (!done) throw new Error(`cannot ${action}: ${path}`)

  return true
}

/** Platform backed by native globals installed by the embedded host. */
export const createQuickJsPlatform = (): Platform => {
  const info = JSON.parse(__pulsarPlatformInfo()) as PlatformInfo

  return {
    name: info.name,
    kind: info.kind,
    os: info.os,

    env: (name) => __pulsarEnv(name),
    cwd: () => info.cwd,
    appId: () => info.appId,
    paths: async () => JSON.parse(__pulsarPaths()) as AppPaths,

    readFile: (path, encoding: FsEncoding = "utf8") => __pulsarReadFile(path, encoding),
    writeFile: async (path, content, encoding: FsEncoding = "utf8") => {
      return requireWrite(await __pulsarWriteFile(path, content, encoding), path)
    },
    writeFileAtomic: async (path, content, encoding: FsEncoding = "utf8") => {
      return requireWrite(await __pulsarWriteFileAtomic(path, content, encoding), path)
    },
    appendFile: async (path, content, encoding: FsEncoding = "utf8") => {
      return requireWrite(await __pulsarAppendFile(path, content, encoding), path)
    },
    appendBytes: async (path, bytes) => {
      const buffer = bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength) as ArrayBuffer

      return requireWrite(await __pulsarAppendBytes(path, buffer), path)
    },
    listDir: (path = ".") => __pulsarListDir(path),
    exists: async (path) => __pulsarExists(path),
    stat: async (path) => JSON.parse(__pulsarStat(path)) as FileStat,
    mkdir: async (path, recursive = true) => {
      return requireDone(__pulsarMkdir(path, recursive), "create the directory", path)
    },
    remove: async (path, recursive = false) => {
      return requireDone(await __pulsarRemove(path, recursive), "remove", path)
    },
    rename: async (from, to) => {
      return requireDone(__pulsarRename(from, to), "rename", from)
    },
    copy: async (from, to, recursive = true) => {
      return requireDone(await __pulsarCopy(from, to, recursive), "copy", from)
    },
    moveToTrash: (path) => __pulsarMoveToTrash(path),

    openUrl: async (url) => __pulsarOpenUrl(url),
  }
}
