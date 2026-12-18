import { describe, expect, test } from "bun:test"
import { Column, Row, Text, serialize, diffUiTrees, type UiChild, type UiNode } from "../../../node_modules/pulsar/ui.ts"

// The render path must answer exactly what the SDK's serialize + diff would
// send: the same full tree, or the same patch list.

const nervUi = (globalThis as {
  __nervUi?: { render: (label: string, nodes: unknown[]) => { kind: string; text: string } | null }
}).__nervUi

// A deterministic LCG, so both engines run the same corpus.
const random = (state: { n: number }): number => {
  state.n = (state.n * 1103515245 + 12345) % 2147483648

  return state.n / 2147483648
}

const build = (depth: number, state: { n: number }): unknown[] => {
  const nodes: unknown[] = []

  for (let index = 0; index < 2 + Math.floor(random(state) * 3); index++) {
    const pick = random(state)

    const props: Record<string, unknown> = {
      text: `t${Math.floor(random(state) * 100)}`,
      gap: Math.floor(random(state) * 4),
    }

    if (random(state) < 0.3) props.extra = Math.floor(random(state) * 9)
    if (random(state) < 0.15) props.void = undefined
    if (random(state) < 0.3) props.flag = random(state) < 0.5
    if (random(state) < 0.2) props.key = `k${Math.floor(random(state) * 6)}-${index}`

    if (pick < 0.2 && depth > 0) {
      // A virtualRows node by hand: the rows are its children, and the parent
      // carries their keys.
      nodes.push({
        id: Math.floor(random(state) * 100000),
        type: "virtualRows",
        props: { itemKeys: [1, 2, 3], rowHeight: 24 },
        children: build(depth - 1, state).map((child, index) => {
          const source = child as { key?: string; id: number; type: string; props: Record<string, unknown> }

          return { ...source, props: { ...source.props, key: source.key ?? `i${index}` } }
        }),
        slots: undefined,
      })
    } else if (pick < 0.5 && depth > 0) {
      nodes.push(
        Column(
          { key: (props.key as string) ?? `c${index}` },
          ...(build(depth - 1, state) as UiChild[]),
        ),
      )
    } else {
      nodes.push(Text({ ...props, key: (props.key as string) ?? `t${index}` }))
    }
  }

  return nodes
}

const mutate = (nodes: unknown[], state: { n: number }): unknown[] => {
  const next = nodes.map((node) => {
    const source = node as { key?: string; type: string; props: Record<string, unknown>; children?: unknown[] }

    if (source.type === "text") {
      const props = { ...source.props }

      if (random(state) < 0.5) props.text = `t${Math.floor(random(state) * 100)}`
      if (random(state) < 0.2) props.flag = !props.flag
      if (random(state) < 0.15) delete props.extra
      if (random(state) < 0.15) props.extra = Math.floor(random(state) * 9)

      return { ...source, props }
    }

    const children = source.children ? mutate(source.children, state) : undefined

    if (random(state) < 0.2 && children && children.length > 0) children.pop()
    if (random(state) < 0.2 && children) children.push(Text({ key: `n${Math.floor(random(state) * 99)}` }))

    return { ...source, props: { ...source.props }, children }
  })

  if (random(state) < 0.2 && next.length > 0) next.pop()
  if (random(state) < 0.2) next.push(Text({ key: `n${Math.floor(random(state) * 99)}` }))

  return next
}

describe("the render path", () => {
  test("answers what serialize and the diff would send", () => {
    if (!nervUi?.render) {
      expect(nervUi?.render).toBeUndefined()

      return
    }

    const state = { n: 20261208 }
    let nodes = build(2, state)
    let previous: unknown[] | null = null

    for (let round = 0; round < 60; round++) {
      if (round > 0) nodes = mutate(nodes, state)

      const answer = nervUi.render("parity", nodes)
      const tree = serialize(nodes as UiNode[])

      // What the runtime would do without the engine: the sent tree from the
      // last render, diffed against this one. The sdk's diff may answer with
      // the raw text itself; both forms read the same.
      const asked = previous ? diffUiTrees(previous, tree) : null

      if (asked === null) {
        expect(answer?.kind).toBe("full")

        previous = tree

        continue
      }

      const expected =
        "raw" in asked ? (JSON.parse(asked.raw) as unknown[]) : (asked as unknown[])

      if (expected === null) {
        expect(answer?.kind).toBe("full")
        expect(JSON.parse(answer!.text)).toEqual(tree)
      } else if (expected.length === 0) {
        expect(answer?.kind).toBe("none")
      } else {
        expect(answer?.kind).toBe("patch")
        expect(JSON.parse(answer!.text)).toEqual(expected)
      }

      previous = tree
    }
  })

  test("writes values as JSON.stringify does", () => {
    if (!nervUi?.render) {
      expect(nervUi?.render).toBeUndefined()

      return
    }

    const props = {
      numbers: [1e21, 1e-7, 2 ** 60, -0, NaN, Infinity, 1.5e-300],
      when: new Date(0),
      text: "a\ud800b",
      deep: { big: 1234567890123456789, small: 0.1 + 0.2 },
    }

    const nodes = [Text({ ...props } as never)]

    const answer = nervUi.render("tricky", nodes)

    expect(answer?.kind).toBe("full")
    expect(JSON.parse(answer!.text)).toEqual(JSON.parse(JSON.stringify(serialize(nodes as UiNode[]))))
  })
})

test("a lone surrogate in a key stays in its path", () => {
  if (!nervUi?.render) return

  const nodes = [
    Column(
      { key: "row" },
      Text({ key: "k\ud800", text: "x" }),
      Text({ key: "k\udc00", text: "y" }),
    ),
  ]

  const answer = nervUi.render("surrogate-keys", nodes)

  expect(answer?.kind).toBe("full")

  const tree = JSON.parse(answer!.text) as { children?: { path: string }[] }[]
  const paths = tree[0]?.children?.map((child) => child.path)

  expect(paths).toEqual(["/row/k\ud800", "/row/k\udc00"])
})
