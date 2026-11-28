import { readDir, stat } from "nerv:fs"
import { sha256File } from "nerv:hash"
import { args, exit } from "nerv:process"

import { main } from "./common.ts"

const code = await main(args, { readDir, stat, sha256File, now: Date.now })

if (code !== 0) exit(code)
