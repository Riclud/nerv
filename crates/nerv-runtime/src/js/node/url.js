import { resolve } from "node:path"
import { URL, URLSearchParams } from "nerv:internal/url"

// Node's url: the standard URL and the two file path helpers packages use with
// `import.meta.url`. The legacy `url.parse` is not here.

export const fileURLToPath = (url) => {
  const parsed = typeof url === "string" ? new URL(url) : url

  if (parsed.protocol !== "file:") {
    throw Object.assign(new TypeError("The URL must be of scheme file"), { code: "ERR_INVALID_URL_SCHEME" })
  }

  if (parsed.hostname !== "") {
    throw Object.assign(new TypeError(`File URL host must be "localhost" or empty on linux`), { code: "ERR_INVALID_FILE_URL_HOST" })
  }

  if (/%2f/i.test(parsed.pathname)) {
    throw Object.assign(new TypeError("File URL path must not include encoded / characters"), { code: "ERR_INVALID_FILE_URL_PATH" })
  }

  return decodeURIComponent(parsed.pathname)
}

export const pathToFileURL = (path) => {
  const absolute = resolve(path)
  const trailing = path.endsWith("/") && !absolute.endsWith("/") ? "/" : ""
  // What the URL parser would leave as it is but a path must keep: `%`, `\`, newlines, tabs, `?` and `#`.
  const escaped = (absolute + trailing).replace(/[%\\\n\r\t?#]/g, (character) => encodeURIComponent(character))

  return new URL(`file://${escaped}`)
}

export { URL, URLSearchParams }

export default { URL, URLSearchParams, fileURLToPath, pathToFileURL }
