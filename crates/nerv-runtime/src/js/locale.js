import { opSync } from "nerv:internal/ops"

// The locale of the system, from the environment as Node reads it: LC_ALL, then
// LC_COLLATE, then LANG. `ru_RU.UTF-8` is `ru-RU`; `C` and `POSIX` are `en-US`.
const env = opSync("process.env")
const raw = env.LC_ALL || env.LC_COLLATE || env.LANG || ""
const name = raw.split(".")[0].split("@")[0]

export const systemLocale = name === "" || name === "C" || name === "POSIX" ? "en-US" : name.replace("_", "-")
