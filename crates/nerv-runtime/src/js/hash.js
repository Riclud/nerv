import { op, opSync } from "nerv:internal/ops"

// The lowercase hex SHA-256 of a file. It is read and hashed in Rust; no bytes reach JS.
export const sha256File = (path) => op("hash.sha256File", String(path))

// The lowercase hex SHA-256 of a string (as UTF-8) or of a Uint8Array, at once.
export const sha256 = (data) => opSync("hash.sha256", data)
