// Work that would hold the main thread, done here instead.
self.addEventListener("message", (event) => {
  let total = 0

  for (let i = 0; i < event.data; i++) total += i % 7

  postMessage(total)
  close()
})
