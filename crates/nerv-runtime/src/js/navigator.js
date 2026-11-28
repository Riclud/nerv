import { systemLocale } from "nerv:internal/locale"
import { opSync } from "nerv:internal/ops"

// What a script may ask the runtime about itself, as Node 21 and Deno have it.
export const navigator = {
  userAgent: "nerv/0.1.0",
  language: systemLocale,
  languages: [systemLocale],
  platform: opSync("process.platform").platform,
  hardwareConcurrency: opSync("os.parallelism"),
  [Symbol.toStringTag]: "Navigator",
}
