import { opSync } from "nerv:internal/ops"
import { env } from "nerv:process"

// The UI-tree diff: the patch math of a Pulsar rerender runs in Rust, so the
// engine only hands the two trees over — no JSON on the way. Opt-in while it
// is not yet faster than the SDK's diff across the whole corpus: handing the
// object graphs over the engine boundary costs more than the walk itself,
// until the previous tree lives in Rust.
export const diff = (previous, next) => opSync("ui.diff", previous, next)

if (env.NERV_UI_DIFF === "1") globalThis.__nervUi = { diff }
