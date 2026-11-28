import { raceAbort } from "nerv:internal/abortable"
import { cancellableOp, opSync } from "nerv:internal/ops"

// The lowercase hex SHA-256 of a file. It is read and hashed in Rust; no bytes reach JS.
// Aborting `signal` rejects with its reason and stops the hashing at the next megabyte.
export const sha256File = (path, { signal = null } = {}) => {
  if (signal?.aborted) return Promise.reject(signal.reason)

  const { promise, cancel } = cancellableOp("hash.sha256File", String(path))

  return signal ? raceAbort(promise, signal, cancel) : promise
}

// The lowercase hex SHA-256 of a string (as UTF-8) or of a Uint8Array, at once.
export const sha256 = (data) => opSync("hash.sha256", data)
