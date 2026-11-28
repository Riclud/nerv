import { promises } from "node:fs"

export const {
  readFile,
  writeFile,
  appendFile,
  stat,
  lstat,
  readdir,
  mkdir,
  rm,
  unlink,
  rmdir,
  rename,
  copyFile,
  realpath,
  utimes,
  access,
  constants,
} = promises

export default promises
