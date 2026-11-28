// Waits for `promise`, but settles with the signal's reason as soon as the signal aborts,
// and then tells the runtime to drop the work behind it.
export const raceAbort = (promise, signal, cancel) => {
  return new Promise((resolve, reject) => {
    if (signal.aborted) {
      cancel()
      reject(signal.reason)

      return
    }

    const onabort = () => {
      cancel()
      reject(signal.reason)
    }

    const settle = (settler) => (value) => {
      signal.removeEventListener("abort", onabort)
      settler(value)
    }

    signal.addEventListener("abort", onabort, { once: true })
    promise.then(settle(resolve), settle(reject))
  })
}
