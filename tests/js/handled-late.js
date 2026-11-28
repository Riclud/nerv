const failing = Promise.reject(new Error("caught in the same turn"))

failing.catch((error) => console.log("caught:", error.message))
