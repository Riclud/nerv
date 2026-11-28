const fail = () => {
  throw new TypeError("something went wrong")
}

console.log("before")
fail()
console.log("never printed")
