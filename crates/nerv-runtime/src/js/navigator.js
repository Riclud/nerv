import { opSync } from "nerv:internal/ops"

// What a script may ask the runtime about itself, as Node 21 and Deno have it.
export const navigator = {
  userAgent: "nerv/0.1.0",
  language: "en-US",
  languages: ["en-US"],
  platform: opSync("process.platform").platform,
  hardwareConcurrency: opSync("os.parallelism"),
  [Symbol.toStringTag]: "Navigator",
}
