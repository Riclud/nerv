setTimeout(() => {
  throw new RangeError("from a timer")
}, 1)
setTimeout(() => console.log("never printed"), 20)
