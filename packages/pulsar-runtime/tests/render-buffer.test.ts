import { describe, expect, test } from "bun:test"

type Answer = { kind: string; text: string } | null

type Node = {
  id: number
  type: string
  props: Record<string, unknown>
  children?: Node[]
  events?: string[]
}

const nervUi = (globalThis as {
  __nervUi?: {
    render: (label: string, nodes: unknown[]) => Answer
    renderBuffer?: (label: string, nodes: unknown[]) => Answer
  }
}).__nervUi

const text = (id: number, key: string, value: string): Node => ({
  id,
  type: "text",
  props: { key, text: value },
})

const column = (id: number, key: string, children: Node[]): Node => ({
  id,
  type: "column",
  props: { key },
  children,
})

const many = (count: number, prefix: string): Node[] =>
  Array.from({ length: count }, (_, index) => text(100 + index, `${prefix}${index}`, `v${index}`))

describe("the buffer render path", () => {
  test("answers exactly what the JSON path answers over a corpus", () => {
    if (!nervUi?.render || !nervUi.renderBuffer) {
      expect(nervUi?.renderBuffer).toBeUndefined()

      return
    }

    const frames: Node[][] = []
    let roots: Node[] = [column(1, "root", [text(2, "a", "one"), text(3, "b", "two")])]

    frames.push(roots)
    frames.push(roots)

    roots = [column(1, "root", many(12, "k"))]
    frames.push(roots)

    roots = [
      column(
        1,
        "root",
        roots[0]!.children!.map((child, index) =>
          index < 10 ? text(child.id, child.props.key as string, `changed${index}`) : child
        ),
      ),
    ]
    frames.push(roots)

    roots = [
      column(
        1,
        "root",
        roots[0]!.children!.map((child, index) => ({
          ...child,
          type: index % 2 === 0 ? "button" : "input",
          props: { ...child.props, text: `all${index}` },
        })),
      ),
    ]
    frames.push(roots)

    roots = [
      column(1, "root", [
        ...roots[0]!.children!.slice(0, 5),
        text(500, "inserted", "new"),
        ...roots[0]!.children!.slice(5),
      ]),
    ]
    frames.push(roots)

    roots = [column(1, "root", roots[0]!.children!.filter((child) => child.props.key !== "k7"))]
    frames.push(roots)

    roots = [column(1, "root", [...roots[0]!.children!].reverse())]
    frames.push(roots)

    roots = [
      column(1, "root", [
        { id: 600, type: "text", props: { text: "reordered", key: "k1", gap: 4 } },
      ]),
    ]
    frames.push(roots)

    roots = [
      column(1, "root", [
        { id: 601, type: "text", props: { gap: 4, key: "k1", text: "reordered" } },
      ]),
    ]
    frames.push(roots)

    roots = [column(1, "root", [{ ...roots[0]!.children![0]!, type: "row" }])]
    frames.push(roots)

    roots = [
      column(1, "root", [
        column(2, "inner", [
          column(3, "deeper", [text(4, "leaf", "before")]),
          text(5, "sibling", "same"),
        ]),
      ]),
    ]
    frames.push(roots)

    roots = [
      column(1, "root", [
        column(2, "inner", [
          column(3, "deeper", [text(4, "leaf", "after")]),
          text(5, "sibling", "changed"),
        ]),
      ]),
    ]
    frames.push(roots)

    roots = [
      column(1, "root", [
        { ...roots[0]!.children![0]!, events: ["click", "input"] },
        { ...roots[0]!.children![1]!, events: ["focus"] },
      ]),
    ]
    frames.push(roots)

    roots = [
      column(1, "root", [
        {
          ...roots[0]!.children![0]!,
          props: { ...roots[0]!.children![0]!.props, items: [1, 2, 3], nested: { a: 1, b: [true, null] } },
        },
      ]),
    ]
    frames.push(roots)

    roots = [
      column(1, "root", [
        {
          ...roots[0]!.children![0]!,
          props: { ...roots[0]!.children![0]!.props, items: [3, 2, 1], nested: { a: 2, b: [true, null] } },
        },
      ]),
    ]
    frames.push(roots)

    roots = [
      {
        id: 800,
        type: "list",
        props: { key: "feed", itemKeys: ["alpha", "beta"] },
        children: [
          { id: 801, type: "text", props: { text: "alpha row" } },
          { id: 802, type: "text", props: { text: "beta row" } },
        ],
      },
    ]
    frames.push(roots)

    roots = [
      {
        id: 800,
        type: "list",
        props: { key: "feed", itemKeys: ["alpha", "beta"] },
        children: [
          { id: 801, type: "text", props: { text: "alpha changed" } },
          { id: 802, type: "text", props: { text: "beta row" } },
        ],
      },
    ]
    frames.push(roots)

    frames.push([])
    frames.push([text(700, "alone", "only")])
    frames.push([])

    for (const nodes of frames) {
      const json = nervUi.render("json", nodes)
      const buffer = nervUi.renderBuffer("buffer", nodes)

      expect(buffer).toEqual(json)
    }
  })

  test("a seeded random sequence stays in parity", () => {
    if (!nervUi?.render || !nervUi.renderBuffer) {
      expect(nervUi?.renderBuffer).toBeUndefined()

      return
    }

    const state = { n: 20261208 }
    const random = (): number => {
      state.n = (state.n * 1103515245 + 12345) % 2147483648

      return state.n / 2147483648
    }
    const pick = <T,>(items: T[]): T => items[Math.floor(random() * items.length)]!
    let nextID = 1

    const build = (depth: number): Node => {
      const id = nextID++
      const props: Record<string, unknown> = {
        key: `k${Math.floor(random() * 8)}-${id}`,
        text: `t${Math.floor(random() * 10)}`,
        gap: Math.floor(random() * 5),
      }

      if (random() < 0.3) props.flag = random() < 0.5
      if (random() < 0.25) props.extra = [Math.floor(random() * 3), "x", null]
      if (random() < 0.2) props.nested = { a: Math.floor(random() * 4), b: ["y", true] }

      const node: Node = { id, type: pick(["text", "row", "input", "column"]), props }

      if (depth > 0 && random() < 0.5) {
        const count = 1 + Math.floor(random() * 3)

        node.children = Array.from({ length: count }, () => build(depth - 1))
      }

      if (random() < 0.25) node.events = [pick(["click", "input", "focus"])]

      return node
    }

    const all = (nodes: Node[]): Node[] =>
      nodes.flatMap((node) => [node, ...all(node.children ?? [])])

    const mutate = (roots: Node[]): Node[] => {
      const next = JSON.parse(JSON.stringify(roots)) as Node[]
      const nodes = all(next)
      const node = pick(nodes)
      const roll = random()

      if (roll < 0.3) node.props.text = `u${Math.floor(random() * 10)}`
      else if (roll < 0.45) node.type = pick(["text", "button", "row"])
      else if (roll < 0.6 && node.children && node.children.length > 1) {
        node.children.splice(Math.floor(random() * node.children.length), 1)
      } else if (roll < 0.75) {
        node.children ??= []
        node.children.push(build(1))
      } else if (roll < 0.9 && node.children && node.children.length > 1) {
        node.children.reverse()
      } else {
        node.props.gap = Math.floor(random() * 6)
      }

      if (random() < 0.1 && next.length > 1) next.pop()
      if (random() < 0.1) next.push(build(2))

      return next
    }

    let roots = Array.from({ length: 2 + Math.floor(random() * 3) }, () => build(2))

    for (let round = 0; round < 60; round++) {
      if (round > 0) roots = mutate(roots)

      const json = nervUi.render("json-random", roots)
      const buffer = nervUi.renderBuffer("buffer-random", roots)

      expect(buffer).toEqual(json)
    }
  })
})
