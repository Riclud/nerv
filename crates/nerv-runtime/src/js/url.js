import { opSync } from "nerv:internal/ops"

// URL and URLSearchParams as the WHATWG standard has them. The parsing and the setters are
// the `url` crate's, which follows the standard; this keeps the parts and the pairs.

const PARTS = ["href", "protocol", "username", "password", "host", "hostname", "port", "pathname", "search", "hash"]

const invalid = (input) => {
  return Object.assign(new TypeError(`Invalid URL: ${input}`), { code: "ERR_INVALID_URL", input })
}

let attach
let reparse

export class URLSearchParams {
  #pairs = []
  // The URL whose query this is, kept in step with it.
  #owner = null

  constructor(init = "") {
    if (init instanceof URLSearchParams) {
      this.#pairs = init.#pairs.map(([name, value]) => [name, value])

      return
    }

    if (typeof init === "object" && init !== null && typeof init[Symbol.iterator] === "function") {
      for (const pair of init) {
        const entry = [...pair]

        if (entry.length !== 2) throw new TypeError("Each query pair must be an iterable [name, value] tuple")

        this.#pairs.push([String(entry[0]), String(entry[1])])
      }

      return
    }

    if (typeof init === "object" && init !== null) {
      for (const [name, value] of Object.entries(init)) this.#pairs.push([name, String(value)])

      return
    }

    this.#pairs = opSync("url.parseQuery", String(init))
  }

  static {
    attach = (params, owner) => {
      params.#owner = owner
    }

    reparse = (params, search) => {
      params.#pairs = opSync("url.parseQuery", search)
    }
  }

  #update() {
    if (!this.#owner) return

    const query = this.toString()

    this.#owner.search = query === "" ? "" : `?${query}`
  }

  get size() {
    return this.#pairs.length
  }

  append(name, value) {
    this.#pairs.push([String(name), String(value)])
    this.#update()
  }

  delete(name, value = undefined) {
    const key = String(name)

    this.#pairs = this.#pairs.filter(([each, item]) => each !== key || (value !== undefined && item !== String(value)))
    this.#update()
  }

  get(name) {
    return this.#pairs.find(([each]) => each === String(name))?.[1] ?? null
  }

  getAll(name) {
    return this.#pairs.filter(([each]) => each === String(name)).map(([, value]) => value)
  }

  has(name, value = undefined) {
    return this.#pairs.some(([each, item]) => each === String(name) && (value === undefined || item === String(value)))
  }

  // The first pair of the name takes the value; the others of that name go.
  set(name, value) {
    const key = String(name)
    const index = this.#pairs.findIndex(([each]) => each === key)

    if (index === -1) {
      this.append(key, value)

      return
    }

    this.#pairs[index] = [key, String(value)]
    this.#pairs = this.#pairs.filter(([each], at) => each !== key || at === index)
    this.#update()
  }

  // By name in code units, keeping the order of pairs with the same name.
  sort() {
    this.#pairs = this.#pairs
      .map((pair, index) => [pair, index])
      .sort(([[left], a], [[right], b]) => (left < right ? -1 : left > right ? 1 : a - b))
      .map(([pair]) => pair)
    this.#update()
  }

  forEach(callback, thisArg = undefined) {
    for (const [name, value] of this.#pairs) callback.call(thisArg, value, name, this)
  }

  *entries() {
    for (const [name, value] of this.#pairs) yield [name, value]
  }

  *keys() {
    for (const [name] of this.#pairs) yield name
  }

  *values() {
    for (const [, value] of this.#pairs) yield value
  }

  [Symbol.iterator]() {
    return this.entries()
  }

  toString() {
    return opSync("url.serializeQuery", this.#pairs)
  }

  get [Symbol.toStringTag]() {
    return "URLSearchParams"
  }
}

export class URL {
  #parts
  #params = null

  constructor(url, base = undefined) {
    const input = String(url)

    try {
      this.#parts = base === undefined ? opSync("url.parse", input) : opSync("url.parse", input, String(base))
    } catch {
      throw invalid(input)
    }
  }

  static canParse(url, base = undefined) {
    try {
      new URL(url, base)

      return true
    } catch {
      return false
    }
  }

  static parse(url, base = undefined) {
    try {
      return new URL(url, base)
    } catch {
      return null
    }
  }

  #set(part, value) {
    this.#parts = opSync("url.set", this.#parts.href, part, String(value))

    if (this.#params && part !== "hash") reparse(this.#params, this.#parts.search)
  }

  static {
    for (const part of PARTS) {
      Object.defineProperty(URL.prototype, part, {
        get() {
          return this.#parts[part]
        },
        set(value) {
          if (part !== "href") {
            this.#set(part, value)

            return
          }

          try {
            this.#set(part, value)
          } catch {
            throw invalid(String(value))
          }
        },
        enumerable: true,
        configurable: true,
      })
    }
  }

  get origin() {
    return this.#parts.origin
  }

  get searchParams() {
    if (!this.#params) {
      this.#params = new URLSearchParams(this.#parts.search)
      attach(this.#params, this)
    }

    return this.#params
  }

  toString() {
    return this.#parts.href
  }

  toJSON() {
    return this.#parts.href
  }

  get [Symbol.toStringTag]() {
    return "URL"
  }
}
