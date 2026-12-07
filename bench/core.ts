// The engine's own costs, without any framework around them: how fast an op
// crosses the boundary, how fast the interpreter is on its own, and what a
// run costs to start. `nerv bench/core.ts` prints one line per section.

const bridge = (globalThis as { __nervUi?: { diff: (a: unknown[], b: unknown[]) => unknown } }).__nervUi

const tree = (count: number, mark: number): unknown[] => {
  return Array.from({ length: count }, (_, row) => ({
    id: row,
    type: "text",
    props: { key: `k${row}`, text: `Item ${row}`, gap: 8, score: (row * 7 + mark) % 100, flag: mark === row % 10 },
    path: `/root/k${row}`,
  }))
}

// One converted op call: every node and prop crosses into a Rust value graph
// and back, which is the tax the bridge pays per call.
const bridgeRoundtrip = (): void => {
  if (!bridge) {
    console.log("bridge roundtrip: skipped (no __nervUi)")

    return
  }

  const previous = tree(1000, 0)
  const next = tree(1000, 1)
  const rounds = 20

  let started = performance.now()

  for (let round = 0; round < rounds; round++) bridge.diff(previous, next)

  const ms = (performance.now() - started) / rounds

  console.log(`bridge roundtrip: ${ms.toFixed(2)} ms per call (1000 nodes, 5000 props converted both ways)`)
}

// The interpreter alone: no bridge, no ops — plain JS work on JSON.
const pureJson = (): void => {
  const source = tree(2000, 0)
  const text = JSON.stringify(source)
  const rounds = 30

  let started = performance.now()

  let checksum = 0

  for (let round = 0; round < rounds; round++) {
    const parsed = JSON.parse(text) as Array<Record<string, unknown>>

    checksum += (parsed[round % 100]!.props as { score: number }).score
  }

  const ms = (performance.now() - started) / rounds

  console.log(`pure json: ${ms.toFixed(2)} ms per round (parse + walk of 2000 nodes), checksum ${checksum % 7}`)
}

// A string-heavy loop, the shape renderers and serializers hit.
const strings = (): void => {
  const rounds = 20
  const parts: string[] = []

  let started = performance.now()

  for (let round = 0; round < rounds; round++) {
    parts.length = 0

    for (let row = 0; row < 2000; row++) parts.push(`Item ${row} score ${(row * 7 + round) % 100}`)

    checksum = parts.join("").length
  }

  const ms = (performance.now() - started) / rounds

  console.log(`strings: ${ms.toFixed(2)} ms per round (2000 formatted and joined), length ${checksum % 100}`)

  void checksum
}

let checksum = 0

void checksum

bridgeRoundtrip()
pureJson()
strings()
