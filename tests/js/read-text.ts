import { readText } from "nerv:fs"

const dir = decodeURIComponent(import.meta.url.slice("file://".length).replace(/[^/]+$/, ""))
const [a, b] = await Promise.all([readText(`${dir}fs/a.txt`), readText(`${dir}fs/b.txt`)])

console.log(a.trim(), "|", b.trim())

try {
  await readText(`${dir}fs/missing.txt`)
} catch (error) {
  console.log("missing:", (error as { code: string }).code)
}
