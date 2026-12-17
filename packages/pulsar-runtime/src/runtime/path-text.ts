const WINDOWS = process.platform === "win32"

export const separator = WINDOWS ? "\\" : "/"

/** The parts joined with one separator, repeated ones collapsed. */
export const join = (...parts: string[]): string => {
  const text = parts.filter((part) => part.length > 0).join("/")

  if (text.length === 0) return "."

  const collapsed = text.replace(/\/+/g, "/")

  return WINDOWS ? collapsed.replaceAll("/", "\\") : collapsed
}

/** Everything before the last separator, as node's dirname. */
export const dirname = (path: string): string => {
  const index = Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\"))

  if (index < 0) return "."
  if (index === 0) return path.slice(0, 1)

  return path.slice(0, index)
}

/** The parts joined, then `.` and `..` resolved textually. */
export const resolve = (...parts: string[]): string => {
  const joined = join(...parts)
  const prefix = joined.startsWith("/") ? "/" : ""
  const segments: string[] = []

  for (const part of joined.split(/[\\/]/)) {
    if (part === "" || part === ".") continue

    if (part === "..") {
      segments.pop()

      continue
    }

    segments.push(part)
  }

  return prefix + segments.join(separator)
}
