import { opSync } from "nerv:internal/ops"

// The UI-tree diff: the patch math of a Pulsar rerender runs in Rust, so the
// engine only hands the trees over — no JSON on the way. This array form is
// the reference the tests read; the app's runtime uses diffRaw below.
export const diff = (previous, next) => {
  if (previous === last) {
    // The engine still holds the tree this `previous` names: one tree crosses,
    // not two. A cache miss (a first call, another window) falls back here.
    try {
      const patches = opSync("ui.diffCached", next)

      last = next

      return patches
    } catch {
      // No cached tree; the full call below fills it.
    }
  }

  const patches = opSync("ui.diff", previous, next)

  last = next

  return patches
}

// The render path: the app's runtime hands over its raw nodes, and the
// engine walks them into text, diffs against the tree it kept for the
// window, and answers with the patch text — or the full tree. The sdk's own
// serialize and diff never run, and no serialized tree becomes a JS object.
export const render = (label, nodes) => opSync("ui.render", label, nodes)

// The same render over the flat buffer: the engine writes the walked tree into
// NFB1, keeps a mirror per label and diffs columns. The answer is the same
// { kind, text } object render returns.
export const renderBuffer = (label, nodes) => opSync("ui.renderBuffer", label, nodes)

// The same diff, with the patches as the JSON text the host reads. The walk
// reads both trees where they already live, so no patch ever becomes a JS
// object: the bridge carries bytes, not structures.
export const diffRaw = (previous, next) => {
  const raw = opSync("ui.diffRaw", previous, next)

  return raw === null ? null : { raw }
}

// The tree the last call diffed against: the app's runtime passes it back as
// `previous` on the next rerender, and the engine keeps its copy in Rust.
let last = null

globalThis.__nervUi = { diff, diffRaw, render, renderBuffer }
