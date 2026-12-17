import { mkdir } from "fs/promises"
import { homedir } from "os"
import { computePaths, currentAppId } from "./compute-paths.ts"
import type { AppPaths } from "../platform.ts"

export { computePaths, currentAppId }

const ensured = new Map<string, Promise<AppPaths>>()

const ensurePaths = async (id: string) => {
  const paths = computePaths(id, process.platform, homedir(), process.env)

  await Promise.all([
    mkdir(paths.data, { recursive: true }),
    mkdir(paths.config, { recursive: true }),
    mkdir(paths.cache, { recursive: true }),
  ])

  return paths
}

/** Drop the memoized paths, so tests can isolate their environment. */
export const resetAppPaths = (): void => {
  ensured.clear()
}

/** Resolved paths with data/config/cache ensured to exist. */
export const appPaths = async (): Promise<AppPaths> => {
  const id = currentAppId()
  const cached = ensured.get(id)

  if (cached) return cached

  const pending = ensurePaths(id).catch((e) => {
    ensured.delete(id)

    throw e
  })

  ensured.set(id, pending)

  return pending
}
