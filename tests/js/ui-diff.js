// The ui.diff op: the patches turn `previous` into `next`, exactly as the
// SDK's own diff would. The apply here is the shape of what a host does.

const { test, expect } = await import("nerv:test")

// Opt-in: the engine exposes the Rust diff under NERV_UI_DIFF=1. Without it
// the SDK's diff runs alone, and these claims are about the op itself.
const ui = globalThis.__nervUi

const clone = (value) => JSON.parse(JSON.stringify(value))

const apply = (tree, patches) => {
  const root = clone(tree)

  for (const patch of patches) {
    const target = (path) => {
      const walk = (node) => {
        if (node.path === path) return node

        for (const child of node.children ?? []) {
          const hit = walk(child)

          if (hit) return hit
        }

        return null
      }

      return root.map(walk).find(Boolean)
    }

    const parentOf = (path) => target(path.split("/").slice(0, -1).join("/"))

    if (patch.op === undefined) {
      const node = target(patch.path)

      if (!node) throw new Error(`no node at ${patch.path}`)

      for (const key of Object.keys(node))
        if (key !== "children" && !(key in patch.node)) delete node[key]

      Object.assign(node, patch.node)

      continue
    }

    if (patch.op === "remove") {
      const parent = parentOf(patch.path)

      parent.children = (parent.children ?? []).filter((child) => child.path !== patch.path)

      continue
    }

    if (patch.op === "insert") {
      const parent = target(patch.path)

      parent.children ??= []
      parent.children.splice(patch.index, 0, patch.node)

      continue
    }

    if (patch.op === "move") {
      const parent = parentOf(patch.path)
      const from = (parent.children ?? []).findIndex((child) => child.path === patch.path)

      parent.children.splice(patch.index, 0, parent.children.splice(from, 1)[0])
    }
  }

  return root
}

const node = (path, props = {}, children = undefined, type = "text") => {
  const out = { id: path.length, type, props, path }

  if (children !== undefined) out.children = children

  return out
}

test("identical trees give no patches", () => {
  if (!ui) return
  const tree = [node("/a", { text: "x" })]
  expect(ui.diff(tree, clone(tree))).toEqual([])
})

test("a prop change is one shallow patch", () => {
  if (!ui) return
  const before = [node("/a", { text: "x", size: 4 })]
  const after = [node("/a", { text: "y", size: 4 })]

  expect(ui.diff(before, after)).toEqual([
    { path: "/a", node: { id: 2, type: "text", props: { text: "y", size: 4 }, path: "/a" }, shallow: true },
  ])
})

test("children can be inserted, removed and moved", () => {
  if (!ui) return
  const before = [node("/a", {}, [node("/a/x", { t: 1 }), node("/a/y", { t: 2 }), node("/a/z", { t: 3 })], "row")]
  const after = [node("/a", {}, [node("/a/y", { t: 2 }), node("/a/n", { t: 9 }), node("/a/x", { t: 1 })], "row")]

  const patches = ui.diff(before, after)

  expect(apply(before, patches)).toEqual(after)
})

test("a big reorder is one full node", () => {
  if (!ui) return
  const kids = (mark) => Array.from({ length: 40 }, (_, index) => node(`/a/k${index}`, { t: index, m: mark }))
  const before = [node("/a", {}, kids(0), "row")]
  const after = [node("/a", {}, [...kids(0)].reverse(), "row")]

  const patches = ui.diff(before, after)

  expect(patches).toEqual([patches[0]])
  expect(patches[0].op).toBeUndefined()
  expect(apply(before, patches)).toEqual(after)
})

test("a changed top path gives null", () => {
  if (!ui) return
  expect(ui.diff([node("/a")], [node("/b")])).toBe(null)
})

test("trees of different sizes give null", () => {
  if (!ui) return
  expect(ui.diff([node("/a")], [node("/a"), node("/b")])).toBe(null)
})

test("a different type keeps the children and patches the own fields", () => {
  if (!ui) return
  const before = [node("/a", { t: 1 }, [node("/a/x", { t: 9 })], "text")]
  const after = [node("/a", { t: 1 }, [node("/a/x", { t: 9 })], "row")]

  expect(apply(before, ui.diff(before, after))).toEqual(after)
})

test("the cached path diffs against the tree the engine kept", () => {
  if (!ui) return

  const before = [node("/a", {}, [node("/a/x", { t: 1 }), node("/a/y", { t: 2 })], "row")]
  const after = [node("/a", {}, [node("/a/y", { t: 2 }), node("/a/x", { t: 9 })], "row")]

  // First call caches `after`; the next call passes it back as `previous`,
  // the way the app's runtime does between rerenders.
  ui.diff(before, after)

  const later = [node("/a", {}, [node("/a/y", { t: 2 }), node("/a/x", { t: 5 })], "row")]

  expect(apply(after, ui.diff(after, later))).toEqual(later)
})

test("a lone surrogate in a prop value and a key stays in the patch text", () => {
  if (!ui) return
  const before = [node("/a", { text: "x" })]
  const after = [node("/a", { text: "\ud800", ["\ud800"]: 1 })]

  const { raw } = ui.diffRaw(before, after)

  expect(raw).toContain('"text":"\\ud800"')
  expect(raw).toContain('"\\ud800":1')
})

test("child paths that differ only by a lone surrogate stay apart", () => {
  if (!ui) return
  const before = [node("/a", {}, [node("/a/\ud800", { t: 1 }), node("/a/\udc00", { t: 2 })], "row")]
  const after = [node("/a", {}, [node("/a/\udc00", { t: 2 }), node("/a/\ud800", { t: 1 })], "row")]

  const { raw } = ui.diffRaw(before, after)

  expect(raw).toContain('"op":"move"')
  expect(raw).toContain("/a/\\udc00")
})

test("reordered prop keys patch in the raw walk, as JSON.stringify sees them", () => {
  if (!ui) return
  const before = [node("/a", { data: { x: 1, y: 2 } })]
  const after = [node("/a", { data: { y: 2, x: 1 } })]

  const { raw } = ui.diffRaw(before, after)
  const patches = JSON.parse(raw)

  expect(patches.length).toBe(1)
  expect(patches[0].shallow).toBe(true)
})

test("reordered prop keys patch in the value walk, as JSON.stringify sees them", () => {
  if (!ui) return
  const before = [node("/a", { data: { x: 1, y: 2 } })]
  const after = [node("/a", { data: { y: 2, x: 1 } })]

  const patches = ui.diff(before, after)

  expect(patches.length).toBe(1)
  expect(patches[0].shallow).toBe(true)
})

test("a typed array equals the index-keyed object JSON.stringify writes for it", () => {
  if (!ui) return
  const bytes = [node("/a", { data: new Uint8Array([1, 2]) })]
  const object = [node("/a", { data: { 0: 1, 1: 2 } })]

  expect(ui.diff(bytes, object)).toEqual([])
  expect(ui.diff(object, bytes)).toEqual([])
})

test("a null diff still caches the tree it compared", () => {
  if (!ui) return

  const seed = [node("/seed", { t: 0 })]

  ui.diff(seed, seed)

  const unmatched = [node("/other", { t: 1 })]

  expect(ui.diff([node("/first", { t: 1 })], unmatched)).toBe(null)

  const later = [node("/other", { t: 2 })]

  expect(apply(unmatched, ui.diff(unmatched, later))).toEqual(later)
})
