// The engine's own costs, without any framework around them: how fast an op
// crosses the boundary, how fast the interpreter is on its own, and what a
// run costs to start. `nerv bench/core.ts` prints one line per section.

const bridge = (globalThis as { __nervUi?: { diff: (a: unknown[], b: unknown[]) => unknown } }).__nervUi

const tree = (count: number, mark: number, touched = count): unknown[] => {
  return Array.from({ length: count }, (_, row) => {
    const changed = row < touched

    return {
      id: row,
      type: "text",
      props: {
        key: `k${row}`,
        text: `Item ${row}`,
        gap: 8,
        score: changed ? (row * 7 + mark) % 100 : row % 100,
        flag: changed && mark === row % 10,
      },
      path: `/root/k${row}`,
    }
  })
}

// One converted op call: every node and prop crosses into a Rust value graph
// and back, which is the tax the bridge pays per call.
const bridgeRoundtrip = (): void => {
  if (!bridge) {
    console.log("bridge roundtrip: skipped (no __nervUi)")

    return
  }

  const rounds = 20

  const measure = (label: string, next: (round: number) => unknown[]): void => {
    let started = performance.now()

    for (let round = 0; round < rounds; round++) bridge.diff(tree(1000, 0), next(round))

    const ms = (performance.now() - started) / rounds

    console.log(`bridge ${label}: ${ms.toFixed(2)} ms per call`)
  }

  // Fresh objects every round, so the engine's own cache never answers: both
  // trees cross, and the diff finds nothing to send.
  measure("equal trees (convert in both ways, no patch)", () => tree(1000, 0))
  measure("10 of 1000 rows changed", (round) => tree(1000, round + 1, 10))
  measure("all 1000 rows changed", (round) => tree(1000, round + 1))
}

// The engine render path: the live JS tree walked in Rust, diffed against the
// tree it kept for the label, and answered as patch text. The comparison point
// for the buffer path (project F).
const renderRoundtrip = (): void => {
  const render = (
    globalThis as { __nervUi?: { render?: (label: string, nodes: unknown[]) => { kind: string; text: string } | null } }
  ).__nervUi?.render

  if (!render) {
    console.log("engine render: skipped (no __nervUi.render)")

    return
  }

  const rounds = 20

  const measure = (label: string, next: (round: number) => unknown[]): void => {
    let started = performance.now()
    let bytes = 0

    for (let round = 0; round < rounds; round++) {
      bytes = render("bench", next(round))?.text.length ?? 0
    }

    const ms = (performance.now() - started) / rounds

    console.log(`engine render ${label}: ${ms.toFixed(2)} ms per call, patch ~${bytes}B`)
  }

  measure("equal trees", () => tree(1000, 0))
  measure("10 of 1000 rows changed", (round) => tree(1000, round + 1, 10))
  measure("all 1000 rows changed", (round) => tree(1000, round + 1))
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
renderRoundtrip()
pureJson()
strings()
