import { opSync } from "nerv:internal/ops"

// Node's `tty`: whether a stream is a terminal, which tools check before they print colours.
const [stdin, stdout, stderr] = opSync("process.terminals")

export const isatty = (fd) => [stdin, stdout, stderr][fd] ?? false

export default { isatty }
