import { describe, expect, test } from "bun:test"
import { diffUiTrees } from "../../../node_modules/pulsar/ui.ts"

// The Rust diff (nerv) must behave like the SDK's own: same applicability,
// and applying either patch set turns `previous` into `next`.

const nervUi = (
  globalThis as {
    __nervUi?: {
      diff: (a: unknown[], b: unknown[]) => unknown[] | null
      diffRaw: (a: unknown[], b: unknown[]) => { raw: string } | null
    }
  }
).__nervUi

type Tree = { path: string; props: Record<string, unknown>; children?: Tree[]; events?: string[]; type: string }

// A deterministic LCG, so both engines run the same corpus.
const seed = 20261208

const random = (state: { n: number }): number => {
  state.n = (state.n * 1103515245 + 12345) % 2147483648

  return state.n / 2147483648
}

const build = (path: string, depth: number, state: { n: number }): Tree => {
  const props: Record<string, unknown> = { text: `t${Math.floor(random(state) * 100)}`, gap: Math.floor(random(state) * 4) }

  if (random(state) < 0.3) props.extra = Math.floor(random(state) * 9)
  if (random(state) < 0.15) props.void = undefined
  if (random(state) < 0.3) props.flag = random(state) < 0.5
  if (random(state) < 0.15) props.off = false

  const node: Tree = { path, props, type: random(state) < 0.5 ? "text" : "row" }

  if (random(state) < 0.25) node.events = random(state) < 0.5 ? ["click"] : ["click", "change"]

  if (depth > 0) {
    const count = Math.floor(random(state) * 5)
    const children: Tree[] = []

    for (let index = 0; index < count; index++) {
      children.push(build(`${path}/k${Math.floor(random(state) * 6)}${index}`, depth - 1, state))
    }

    if (children.length > 0) node.children = children
  }

  return node
}

// Mutates a copy of a tree the way a rerender would: tweaks, inserts, removes,
// moves and the occasional type change, keeping paths unique per parent.
const mutate = (tree: Tree, state: { n: number }): Tree => {
  const next: Tree = { ...tree, props: { ...tree.props } }

  if (random(state) < 0.4) next.props.text = `t${Math.floor(random(state) * 100)}`
  if (random(state) < 0.2) delete next.props.extra
  if (random(state) < 0.2) next.props.extra = Math.floor(random(state) * 9)
  if (random(state) < 0.2) next.props.flag = !next.props.flag
  if (random(state) < 0.2) delete next.props.off
  if (random(state) < 0.2) next.props.off = false
  if (random(state) < 0.15) next.type = next.type === "text" ? "row" : "text"

  const children = (tree.children ?? []).map((child) => mutate(child, state))

  if (children.length > 0) {
    if (random(state) < 0.3) children.pop()
    if (random(state) < 0.3) children.splice(Math.floor(random(state) * children.length), 0, build(`${tree.path}/n`, 0, state))

    if (random(state) < 0.4 && children.length > 1) {
      const from = Math.floor(random(state) * children.length)
      const to = Math.floor(random(state) * children.length)

      children.splice(to, 0, children.splice(from, 1)[0]!)
    }

    next.children = children
  } else if (random(state) < 0.3) {
    next.children = [build(`${tree.path}/n`, 0, state)]
  }

  return next
}

describe("the accelerated ui diff", () => {
  test("matches the SDK diff over a random corpus", () => {
    if (!nervUi) {
      // An engine without the accelerator runs the SDK diff alone; the parity
      // claims only hold where one exists.
      expect(nervUi).toBeUndefined()

      return
    }

    const state = { n: seed }

    for (let round = 0; round < 200; round++) {
      const previous = [build("/root", 3, state)]
      const next = [mutate(previous[0]!, state)]

      // The SDK prefers the raw form; both sides read as patch lists here.
      const unwrap = (result: unknown): unknown[] | null => {
        if (result === null) return null

        return "raw" in (result as { raw: string }) ? (JSON.parse((result as { raw: string }).raw) as unknown[]) : (result as unknown[])
      }

      const js = unwrap(diffUiTrees(previous, next))
      const rust = nervUi.diff(previous, next) as unknown[] | null

      // The strongest claim, and one that needs no re-implementation of the
      // host's apply: the two diff engines emit the same patches — the value
      // op as arrays, and the raw walk as the JSON text the host reads.
      expect((js === null) === (rust === null)).toBe(true)
      expect(JSON.stringify(rust)).toBe(JSON.stringify(js))

      const raw = nervUi.diffRaw(previous, next)

      expect((raw === null) === (js === null)).toBe(true)

      if (raw !== null && js !== null) {
        expect(JSON.parse(raw.raw)).toEqual(js)
      }
    }
  })

  test("compares props as JSON.stringify does", () => {
    if (!nervUi) {
      expect(nervUi).toBeUndefined()

      return
    }

    const node = (props: Record<string, unknown>) => [{ path: "/", type: "t", props }]

    const left = node({ a: NaN, list: [undefined], gone: undefined })
    const right = node({ a: null, list: [null] })

    expect(nervUi.diff(left, right)).toEqual([])
  })

  test("keeps the prop order JSON.stringify sees", () => {
    if (!nervUi) {
      expect(nervUi).toBeUndefined()

      return
    }

    const node = (props: Record<string, unknown>) => [{ path: "/", type: "t", props }]

    const left = node({ data: { x: 1, y: 2 } })
    const right = node({ data: { y: 2, x: 1 } })

    expect(nervUi.diff(left, right)).not.toEqual([])
    expect(nervUi.diff(left, node({ data: { x: 1, y: 2 } }))).toEqual([])
  })

  test("reads a Uint8Array as the object JSON.stringify writes", () => {
    if (!nervUi) {
      expect(nervUi).toBeUndefined()

      return
    }

    const node = (props: Record<string, unknown>) => [{ path: "/", type: "t", props }]

    const bytes = node({ data: new Uint8Array([1, 2]) })
    const object = node({ data: { 0: 1, 1: 2 } })

    expect(nervUi.diff(bytes, object)).toEqual([])
    expect(nervUi.diff(object, bytes)).toEqual([])
  })
})
