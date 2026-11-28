// util.parseArgs; parse-args.expected is what Node 26 prints.
import { parseArgs } from "node:util"

const show = (value) => console.log(JSON.stringify(value))

const options = {
  library: { type: "string", default: "/lib" },
  tag: { type: "string", multiple: true, short: "t", default: [] },
  merge: { type: "boolean", default: false },
  verbose: { type: "boolean", short: "v" },
  kind: { type: "string", short: "k" },
}

const parse = (args, extra = {}) => {
  try {
    const { values, positionals } = parseArgs({ args, options, allowPositionals: true, ...extra })

    return [{ ...values }, positionals]
  } catch (error) {
    return [error.code, error.message]
  }
}

show(parse(["import", "a.jpg", "--kind", "photo", "--tag", "x", "-t", "y", "--merge"]))
show(parse(["--library=/other", "-vk", "video", "--", "--not-an-option", "b"]))
show(parse(["-kphoto", "--tag=a=b", "last"]))
show(parse([]))
show(parse(["--nope"]))
show(parse(["--merge=yes"]))
show(parse(["--kind"]))
show(parse(["plain"], { allowPositionals: false }))
show(parse(["--nope", "x"], { strict: false }))
