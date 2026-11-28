// URL and URLSearchParams; url.expected is what Node 26 prints.
import { fileURLToPath, pathToFileURL, URL as NodeURL } from "node:url"

const show = (...values) => console.log(JSON.stringify(values))
const parts = (url) => [url.href, url.origin, url.protocol, url.username, url.password, url.host, url.hostname, url.port, url.pathname, url.search, url.hash]

show(parts(new URL("https://user:pw@EXAMPLE.com:8080/a/../b/./c?x=1&y=2#frag")))
show(parts(new URL("../up?q", "http://h.test/one/two/three")), parts(new URL("//other.test/p", "https://base.test")))
show(parts(new URL("file:///home/u/a%20b.txt")), parts(new URL("mailto:someone@example.com")), parts(new URL("http://[::1]:80/")))
show(parts(new URL("https://münchen.de/ü?ä=ö")), new URL("http://h/a b").pathname, new URL("HTTP://h:443").port, new URL("https://h:443").port)

for (const bad of ["", "nope", "http://", "http://a b/", "https://h:99999"]) show(bad, URL.canParse(bad), URL.parse(bad))

try {
  new URL("not a url")
} catch (error) {
  show(error.name, error.code)
}

const url = new URL("https://h.test/path?a=1")

url.pathname = "/new path"
url.hash = "top"
url.port = "8443"
url.protocol = "ftp"
url.hostname = "other.test"
url.search = "b=2"
show(url.href, String(url), JSON.stringify({ url }))
url.port = "nope"
url.protocol = "1bad"
show(url.href)
url.href = "http://reset.test/"
show(url.href)

const params = new URLSearchParams("?a=1&b=x+y&a=3&c=%F0%9F%98%80&d")

show([...params], params.get("a"), params.getAll("a"), params.get("none"), params.has("d"), params.has("a", "3"), params.size)
params.append("e", "1 2&3=4")
params.set("a", "only")
params.delete("b")
show(params.toString(), [...params.keys()], [...params.values()])

const sorted = new URLSearchParams([["z", "1"], ["a", "2"], ["z", "0"], ["b", "3"]])

sorted.sort()
show(sorted.toString(), new URLSearchParams({ k: "v", n: 1 }).toString(), new URLSearchParams(sorted).toString())

const linked = new URL("https://h.test/?x=1")

linked.searchParams.append("y", "2 3")
show(linked.href, linked.search)
linked.search = "?only=me"
show([...linked.searchParams])
linked.searchParams.delete("only")
show(linked.href)

show(NodeURL === URL, fileURLToPath("file:///tmp/a%20b/c.txt"), pathToFileURL("/tmp/a b/#x%y").href, fileURLToPath(new URL("file:///x")))

try {
  fileURLToPath("https://h/")
} catch (error) {
  show(error.code)
}

show(Object.prototype.toString.call(new URL("http://h")), Object.prototype.toString.call(params))
