import { op } from "nerv:internal/ops"

op("no.such.op").catch((error) => console.log(error.code, error.message))
