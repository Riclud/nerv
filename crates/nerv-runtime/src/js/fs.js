import { op } from "nerv:internal/ops"

export const readText = (path) => op("fs.readText", String(path))
