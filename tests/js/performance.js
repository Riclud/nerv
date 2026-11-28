const first = performance.now()

await new Promise((resolve) => setTimeout(resolve, 20))

const second = performance.now()
const origin = performance.timeOrigin

console.log(typeof first, first >= 0, first < 1000)
console.log(second - first >= 19, second - first < 500)
console.log(first % 1 !== 0 || second % 1 !== 0)
console.log(Math.abs(origin + second - Date.now()) < 50)
console.log(performance.timeOrigin === origin, JSON.stringify(performance) === JSON.stringify({ timeOrigin: origin }))
console.log(Object.prototype.toString.call(performance))
