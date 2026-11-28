import { opSync } from "nerv:internal/ops"

try {
  opSync("no.such.op")
} catch (error) {
  console.log(error.code, error.message)
}
