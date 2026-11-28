import { systemLocale } from "nerv:internal/locale"
import { opSync } from "nerv:internal/ops"

// Intl, as far as nerv has it: Collator, by ICU4X's collator. QuickJS has no Intl, so the
// rest (DateTimeFormat, NumberFormat, ...) is not here yet.

const DEFAULT_LOCALE = systemLocale

const SENSITIVITIES = ["base", "accent", "case", "variant"]

const localeOf = (locales) => {
  const first = Array.isArray(locales) ? locales[0] : locales

  return first === undefined ? DEFAULT_LOCALE : String(first)
}

const resolve = (locales, options = {}) => {
  const { sensitivity = "variant", numeric = false, ignorePunctuation = false, usage = "sort" } = options ?? {}

  if (!SENSITIVITIES.includes(sensitivity)) {
    throw new RangeError(`Value ${sensitivity} out of range for Intl.Collator options property sensitivity`)
  }

  return { locale: localeOf(locales), usage, sensitivity, ignorePunctuation: Boolean(ignorePunctuation), numeric: Boolean(numeric) }
}

const idOf = (resolved) => {
  return opSync("intl.collator", resolved.locale, resolved.sensitivity, resolved.numeric, resolved.ignorePunctuation)
}

export class Collator {
  #resolved
  #compare

  constructor(locales = undefined, options = undefined) {
    this.#resolved = resolve(locales, options)

    const id = idOf(this.#resolved)

    this.#compare = (left, right) => opSync("intl.compare", id, String(left), String(right))
  }

  static supportedLocalesOf(locales) {
    return (Array.isArray(locales) ? locales : [locales]).filter((locale) => locale !== undefined).map(String)
  }

  /** A function that compares two strings, bound to this collator, for `sort`. */
  get compare() {
    return this.#compare
  }

  resolvedOptions() {
    return { ...this.#resolved, collation: "default", caseFirst: "false" }
  }

  get [Symbol.toStringTag]() {
    return "Intl.Collator"
  }
}

// One collator for each locale and options `localeCompare` is called with.
const kept = new Map()

export const compareStrings = (left, right, locales, options) => {
  const resolved = resolve(locales, options)
  const key = `${resolved.locale}|${resolved.sensitivity}|${resolved.numeric}|${resolved.ignorePunctuation}`

  let id = kept.get(key)

  if (id === undefined) {
    id = idOf(resolved)
    kept.set(key, id)
  }

  return opSync("intl.compare", id, left, right)
}

export const Intl = { Collator }
