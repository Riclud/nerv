import { cancellableOp, op } from "nerv:internal/ops"

const show = (value) => console.log(JSON.stringify(value))

// A promise that has not settled when the timer fires is pending.
const timeout = new Promise((resolve) => setTimeout(resolve, 100, "pending"))
const settled = (promise) => {
  return Promise.race([promise.then(() => "settled", () => "rejected"), timeout])
}

// An op that failed before it started is cancelled out of the queue of answers.
const unknown = cancellableOp("no.such.op")

unknown.cancel()
unknown.cancel()
show(await settled(unknown.promise))

// A finished op ignores cancel, and the value stays what it was.
const done = cancellableOp("fs.exists", ".")

show(await done.promise)
done.cancel()
show(await done.promise)

// Cancelled right after the start, while the work may be running, done, or its answer
// already on its way: none of them settles, none of them is waited for.
const racing = []

for (let round = 0; round < 300; round += 1) {
  const started = cancellableOp("fs.exists", ".")

  racing.push(started.promise)
  started.cancel()
}

show(await Promise.all(racing.map(settled)).then((all) => new Set(all).size))
show(await settled(racing[0]))

// Ops that were not cancelled still answer, whatever happened around them.
show(await op("fs.exists", "."))
show(await Promise.all([op("fs.exists", "."), op("fs.exists", "/no/such/place")]))
show(typeof cancellableOp("fs.exists", ".").cancel)
