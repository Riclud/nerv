import { stderr, stdout } from "nerv:process"

// Text goes out as it is: no newline is added, and bytes are taken as UTF-8.
stdout.write("a")
stdout.write(new TextEncoder().encode("é\n"))
console.log("line")
process.stdout.write("c", () => stdout.write("|callback\n"))
stderr.write("err ")
process.stderr.write("more\n")
console.log(typeof stdout.isTerminal, typeof process.stdout.isTTY, process.stdout.fd, process.stderr.fd)
