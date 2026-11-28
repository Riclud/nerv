// QuickJS keeps only the frames in an error's stack; Node and Bun begin it with the line
// `Name: message`, and code that prints `error.stack` counts on it. That line is put in
// front here, when the stack is read. A stack a script sets is its own property and stays
// as it was given.
(() => {
  const { get, set } = Object.getOwnPropertyDescriptor(Error.prototype, "stack")

  Object.defineProperty(Error.prototype, "stack", {
    get() {
      const frames = get.call(this)

      if (typeof frames !== "string") return frames

      let head

      try {
        head = String(this)
      } catch {
        // A name or message that throws when read leaves the frames alone.
        return frames
      }

      const rest = frames.trimEnd()

      return rest === "" ? head : `${head}\n${rest}`
    },
    set,
    configurable: true,
  })
})()
