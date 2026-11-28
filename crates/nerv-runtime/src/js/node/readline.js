import { EventEmitter } from "node:events"

// Node's `readline` for lines from a stream: `line` events, `close` at the end of the input,
// and the lines as an async iterator. There is no terminal editing or prompt.
class Interface extends EventEmitter {
  constructor(options) {
    super()

    const input = options.input ?? options
    const queue = []
    const waiters = []

    let pending = ""

    this.closed = false
    this.input = input
    this.queue = queue
    this.waiters = waiters

    const push = (line) => {
      if (waiters.length > 0) return waiters.shift()({ value: line, done: false })

      queue.push(line)
    }

    input.setEncoding?.("utf8")
    input.on("data", (piece) => {
      pending += typeof piece === "string" ? piece : piece.toString()

      const lines = pending.split(/\r?\n/)

      pending = lines.pop()

      for (const line of lines) {
        this.emit("line", line)
        push(line)
      }
    })
    input.on("end", () => {
      if (pending !== "") {
        this.emit("line", pending)
        push(pending)
      }

      this.close()
    })
  }

  close() {
    if (this.closed) return

    this.closed = true
    this.input.pause?.()
    this.emit("close")

    for (const waiter of this.waiters.splice(0)) waiter({ value: undefined, done: true })
  }

  [Symbol.asyncIterator]() {
    return {
      next: () => {
        if (this.queue.length > 0) return Promise.resolve({ value: this.queue.shift(), done: false })
        if (this.closed) return Promise.resolve({ value: undefined, done: true })

        return new Promise((resolve) => this.waiters.push(resolve))
      },
      return: () => {
        this.close()

        return Promise.resolve({ value: undefined, done: true })
      },
      [Symbol.asyncIterator]() {
        return this
      },
    }
  }
}

export const createInterface = (options) => new Interface(options)

export { Interface }

export default { createInterface, Interface }
