import { op } from "nerv:internal/ops"

export const readText = (path) => op("fs.readText", String(path))

export const readBytes = (path) => op("fs.readBytes", String(path))

export const writeText = (path, text) => op("fs.writeText", String(path), text)

export const writeBytes = (path, bytes) => op("fs.writeBytes", String(path), bytes)

export const appendText = (path, text) => op("fs.appendText", String(path), text)
