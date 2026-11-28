import { opSync } from "nerv:internal/ops"

class Performance {
  // Milliseconds with the fraction of a millisecond, counted from the start of the runtime.
  now() {
    return opSync("time.now")
  }

  // The start of the runtime on the wall clock, in milliseconds since 1970.
  get timeOrigin() {
    return opSync("time.origin")
  }

  toJSON() {
    return { timeOrigin: this.timeOrigin }
  }

  get [Symbol.toStringTag]() {
    return "Performance"
  }
}

export const performance = new Performance()
