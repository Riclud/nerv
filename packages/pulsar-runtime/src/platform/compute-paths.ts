import { basename, join } from "path"
import { App } from "pulsar"
import { sanitizeAppId } from "../caps/paths.ts"
import type { AppPaths } from "../platform.ts"

/** Pure path resolution per platform, easy to unit test. */
export const computePaths = (
  appId: string,
  platform: string,
  home: string,
  env: Record<string, string | undefined>,
): AppPaths => {
  const id = sanitizeAppId(appId)
  const temp = env.TMPDIR ?? env.TEMP ?? (platform === "win32" ? join(home, "AppData", "Local", "Temp") : "/tmp")

  if (platform === "darwin") {
    return {
      data: join(home, "Library", "Application Support", id),
      config: join(home, "Library", "Application Support", id),
      cache: join(home, "Library", "Caches", id),
      temp,
      home,
    }
  }

  if (platform === "win32") {
    const roaming = env.APPDATA ?? join(home, "AppData", "Roaming")
    const local = env.LOCALAPPDATA ?? join(home, "AppData", "Local")

    return {
      data: join(roaming, id),
      config: join(roaming, id),
      cache: join(local, id, "cache"),
      temp,
      home,
    }
  }

  return {
    data: join(env.XDG_DATA_HOME ?? join(home, ".local", "share"), id),
    config: join(env.XDG_CONFIG_HOME ?? join(home, ".config"), id),
    cache: join(env.XDG_CACHE_HOME ?? join(home, ".cache"), id),
    temp,
    home,
  }
}

/** The name under which this app stores its data (config id > app dir > cwd). */
export const currentAppId = (): string => {
  const appId = App.current?.config.id

  if (appId) return sanitizeAppId(appId)

  const appDir = process.env.PULSAR_APP

  if (appDir) return sanitizeAppId(basename(appDir))

  return sanitizeAppId(basename(process.cwd()))
}
