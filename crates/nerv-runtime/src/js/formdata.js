// FormData, and the two encodings a form travels in: multipart/form-data, which carries
// files, and application/x-www-form-urlencoded. A body made of one is encoded on the way
// out, and `formData()` reads either back.

const encoder = new TextEncoder()
const decoder = new TextDecoder()

// A value is a string or a File; a Blob that is not a File becomes one named "blob".
const entryOf = (name, value, filename) => {
  if (!(value instanceof Blob)) return [String(name), String(value)]

  if (filename === undefined && value instanceof File) return [String(name), value]

  return [String(name), new File([value], filename ?? (value instanceof File ? value.name : "blob"), { type: value.type })]
}

export class FormData {
  #entries = []

  constructor(form = undefined) {
    if (form !== undefined) throw new TypeError("nerv has no HTML forms to read a FormData from")
  }

  append(name, value, filename = undefined) {
    this.#entries.push(entryOf(name, value, filename))
  }

  set(name, value, filename = undefined) {
    const entry = entryOf(name, value, filename)
    const index = this.#entries.findIndex(([each]) => each === entry[0])

    if (index === -1) {
      this.#entries.push(entry)

      return
    }

    this.#entries[index] = entry
    this.#entries = this.#entries.filter(([each], at) => each !== entry[0] || at === index)
  }

  get(name) {
    return this.#entries.find(([each]) => each === String(name))?.[1] ?? null
  }

  getAll(name) {
    return this.#entries.filter(([each]) => each === String(name)).map(([, value]) => value)
  }

  has(name) {
    return this.#entries.some(([each]) => each === String(name))
  }

  delete(name) {
    this.#entries = this.#entries.filter(([each]) => each !== String(name))
  }

  forEach(callback, thisArg = undefined) {
    for (const [name, value] of this.#entries) callback.call(thisArg, value, name, this)
  }

  *entries() {
    yield* this.#entries.map(([name, value]) => [name, value])
  }

  *keys() {
    for (const [name] of this.#entries) yield name
  }

  *values() {
    for (const [, value] of this.#entries) yield value
  }

  [Symbol.iterator]() {
    return this.entries()
  }

  get [Symbol.toStringTag]() {
    return "FormData"
  }
}

// Quotes and line breaks in a name are escaped as the HTML standard says.
const escapeName = (name) => name.replace(/\r\n|\r|\n/g, "\r\n").replace(/"/g, "%22").replace(/\n/g, "%0A").replace(/\r/g, "%0D")

const join = (pieces) => {
  const bytes = new Uint8Array(pieces.reduce((sum, piece) => sum + piece.length, 0))

  let offset = 0

  for (const piece of pieces) {
    bytes.set(piece, offset)
    offset += piece.length
  }

  return bytes
}

/** The form as a multipart body: `{ bytes, type }`, the type carrying its boundary. */
export const encodeMultipart = (form) => {
  const random = crypto.getRandomValues(new Uint8Array(12))
  const boundary = `----nervFormBoundary${Array.from(random, (byte) => byte.toString(16).padStart(2, "0")).join("")}`
  const pieces = []

  for (const [name, value] of form) {
    let head = `--${boundary}\r\nContent-Disposition: form-data; name="${escapeName(name)}"`

    if (value instanceof File) {
      head += `; filename="${escapeName(value.name)}"\r\nContent-Type: ${value.type || "application/octet-stream"}`
    }

    pieces.push(encoder.encode(`${head}\r\n\r\n`))
    pieces.push(value instanceof File ? value.bytesNow() : encoder.encode(value.replace(/\r\n|\r|\n/g, "\r\n")))
    pieces.push(encoder.encode("\r\n"))
  }

  pieces.push(encoder.encode(`--${boundary}--\r\n`))

  return { bytes: join(pieces), type: `multipart/form-data; boundary=${boundary}` }
}

const indexOf = (bytes, needle, from) => {
  outer: for (let index = from; index + needle.length <= bytes.length; index++) {
    for (let at = 0; at < needle.length; at++) {
      if (bytes[index + at] !== needle[at]) continue outer
    }

    return index
  }

  return -1
}

// `name="x"; filename="y"` read out of a Content-Disposition header.
const parameter = (header, key) => {
  const match = header.match(new RegExp(`(?:^|;)\\s*${key}="((?:[^"\\\\]|\\\\.)*)"`, "i"))

  return match ? match[1].replace(/%22/g, '"').replace(/%0A/gi, "\n").replace(/%0D/gi, "\r") : null
}

const parseMultipart = (bytes, boundary) => {
  const form = new FormData()
  const delimiter = encoder.encode(`--${boundary}`)
  const blank = encoder.encode("\r\n\r\n")

  let start = indexOf(bytes, delimiter, 0)

  while (start !== -1) {
    const after = start + delimiter.length

    // `--` after the boundary closes the body.
    if (bytes[after] === 45 && bytes[after + 1] === 45) return form

    const headStart = after + 2
    const headEnd = indexOf(bytes, blank, headStart)

    if (headEnd === -1) break

    const next = indexOf(bytes, delimiter, headEnd + 4)

    if (next === -1) break

    const headers = decoder.decode(bytes.subarray(headStart, headEnd)).split("\r\n")
    const disposition = headers.find((line) => /^content-disposition:/i.test(line)) ?? ""
    const typeLine = headers.find((line) => /^content-type:/i.test(line))
    const name = parameter(disposition, "name")
    const filename = parameter(disposition, "filename")
    const content = bytes.subarray(headEnd + 4, next - 2)

    if (name !== null) {
      const type = typeLine ? typeLine.slice(typeLine.indexOf(":") + 1).trim() : "text/plain"

      form.append(name, filename === null ? decoder.decode(content) : new File([content], filename, { type }))
    }

    start = next
  }

  throw new TypeError("the multipart body ends before its closing boundary")
}

/** A body read as a form, by its content type. */
export const decodeForm = (bytes, contentType) => {
  const type = String(contentType ?? "")

  if (/^application\/x-www-form-urlencoded/i.test(type)) {
    const form = new FormData()

    for (const [name, value] of new URLSearchParams(decoder.decode(bytes))) form.append(name, value)

    return form
  }

  const boundary = type.match(/^multipart\/form-data;.*boundary=(?:"([^"]+)"|([^;]+))/i)

  if (boundary) return parseMultipart(bytes, boundary[1] ?? boundary[2].trim())

  throw new TypeError(`a body of type ${type || "none"} cannot be read as a form`)
}
