const sleep = (ms: number): Promise<void> => new Promise((resolve) => setTimeout(resolve, ms))

const started = Date.now()

await sleep(30)

console.log("waited at least 30 ms:", Date.now() - started >= 30)
