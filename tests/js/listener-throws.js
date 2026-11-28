const target = new EventTarget()

target.addEventListener("x", () => {
  throw new Error("listener failed")
})
target.addEventListener("x", () => console.log("the next listener still runs"))

console.log("dispatched", target.dispatchEvent(new Event("x")))
