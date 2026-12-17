import { readText } from "nerv:fs"
import { join } from "./path-text.ts"
import type { AppManifest } from "pulsar"

/** Read pulsar.json from disk. */
export const loadManifestFromDisk = async (appDir: string): Promise<AppManifest | null> => {
  try {
    const raw = await readText(join(appDir, "pulsar.json"))
    const parsed = JSON.parse(raw) as unknown

    if (parsed && typeof parsed === "object" && !Array.isArray(parsed)) return parsed as AppManifest
  } catch {
    // A missing or broken pulsar.json means no manifest.
  }

  return null
}
