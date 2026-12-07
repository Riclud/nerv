import { opSync } from "nerv:internal/ops"
import { env } from "nerv:process"

// The UI-tree diff: the patch math of a Pulsar rerender runs in Rust, so the
// engine only hands the trees over — no JSON on the way.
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

// The same diff, with the patches as the JSON text the host reads. The app's
// runtime splices the text into its frame, so no patch ever becomes a JS
// object: the bridge carries bytes, not structures.
export const diffRaw = (previous, next) => {
  if (previous === last) {
    try {
      const raw = opSync("ui.diffCachedRaw", next)

      last = next

      return raw === null ? null : { raw }
    } catch {
      // No cached tree; the full call below fills it.
    }
  }

  const raw = opSync("ui.diffRaw", previous, next)

  last = next

  return raw === null ? null : { raw }
}

// The tree the last call diffed against: the app's runtime passes it back as
// `previous` on the next rerender, and the engine keeps its copy in Rust.
let last = null

if (env.NERV_UI_DIFF === "1") globalThis.__nervUi = { diff, diffRaw }
