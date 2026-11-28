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
  symlink,
  readlink,
  cp,
  realpath,
  utimes,
  access,
  mkdtemp,
  chmod,
  open,
  watch,
  constants,
} = promises

export default promises
