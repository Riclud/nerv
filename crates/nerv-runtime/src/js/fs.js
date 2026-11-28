import { op } from "nerv:internal/ops"

export const readText = (path) => op("fs.readText", String(path))

export const readBytes = (path) => op("fs.readBytes", String(path))

export const writeText = (path, text) => op("fs.writeText", String(path), text)

export const writeBytes = (path, bytes) => op("fs.writeBytes", String(path), bytes)

export const appendText = (path, text) => op("fs.appendText", String(path), text)

export const stat = (path) => op("fs.stat", String(path))

export const lstat = (path) => op("fs.lstat", String(path))

export const readDir = (path) => op("fs.readDir", String(path))

export const mkdir = (path, { recursive = false } = {}) => {
  return op("fs.mkdir", String(path), Boolean(recursive))
}

export const remove = (path, { recursive = false } = {}) => {
  return op("fs.remove", String(path), Boolean(recursive))
}

export const rename = (from, to) => op("fs.rename", String(from), String(to))

export const copyFile = (from, to) => op("fs.copyFile", String(from), String(to))

export const exists = (path) => op("fs.exists", String(path))

export const setTimes = (path, atimeMs, mtimeMs) => {
  return op("fs.setTimes", String(path), atimeMs, mtimeMs)
}

export const realPath = (path) => op("fs.realPath", String(path))
