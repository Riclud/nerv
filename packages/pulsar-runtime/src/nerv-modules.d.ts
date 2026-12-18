declare module "nerv:process" {
  export const env: Record<string, string | undefined>
  export const cwd: () => string
  export const spawn: (
    command: string,
    args?: string[],
    options?: Record<string, unknown>,
  ) => Promise<{ exited: Promise<number> }>
}

declare module "nerv:fs" {
  export interface DirEntry {
    name: string
    isFile: boolean
    isDirectory: boolean
    isSymlink: boolean
  }

  export interface Stat {
    size: number
    isFile: boolean
    isDirectory: boolean
    isSymlink: boolean
    mtimeMs: number
    atimeMs: number
    birthtimeMs: number
    mode: number
  }

  export interface FileHandle {
    write(data: string | Uint8Array): Promise<void>
    sync(): Promise<void>
    close(): Promise<void>
  }

  export interface Watcher {
    close(): void
  }

  export interface OpenOptions {
    read?: boolean
    write?: boolean
    append?: boolean
    create?: boolean
    truncate?: boolean
    createNew?: boolean
  }

  export const readText: (path: string) => Promise<string>
  export const readBytes: (path: string) => Promise<Uint8Array>
  export const readMany: (paths: string[]) => Promise<Uint8Array[]>
  export const writeText: (path: string, text: string) => Promise<void>
  export const writeBytes: (path: string, bytes: Uint8Array) => Promise<void>
  export const writeMany: (entries: Array<[string, string | Uint8Array]>) => Promise<void>
  export const appendText: (path: string, text: string) => Promise<void>
  export const stat: (path: string) => Promise<Stat>
  export const readDir: (path: string) => Promise<DirEntry[]>
  export const mkdir: (path: string, options?: { recursive?: boolean }) => Promise<void>
  export const remove: (path: string, options?: { recursive?: boolean }) => Promise<void>
  export const removeMany: (paths: string[], options?: { recursive?: boolean }) => Promise<void>
  export const rename: (from: string, to: string) => Promise<void>
  export const copyFile: (from: string, to: string) => Promise<void>
  export const copyMany: (pairs: Array<[string, string]>) => Promise<void>
  export const exists: (path: string) => Promise<boolean>
  export const open: (path: string, options?: OpenOptions) => Promise<FileHandle>
  export const watch: (
    path: string,
    onEvents: (events: Array<[string, string | null]>) => void,
    options?: { recursive?: boolean },
  ) => Watcher
}
