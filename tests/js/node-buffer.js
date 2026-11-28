// Node's Buffer as nerv copies it; node-buffer.expected is what Node 26 prints.
import { Buffer as Imported } from "node:buffer"

const show = (...values) => console.log(JSON.stringify(values))

show(Imported === Buffer, Buffer.isBuffer(Buffer.alloc(1)), Buffer.isBuffer(new Uint8Array(1)))

const text = Buffer.from("héllo wörld ✓")

show(text.length, text.toString(), text.toString("hex"), text.toString("base64"), text.toString("base64url"))
show(Buffer.from(text.toString("base64"), "base64").toString(), Buffer.from("68656c6c6f", "hex").toString(), Buffer.from("aGk", "base64url").toString())
show(Buffer.from("aGk=\n", "base64").toString(), Buffer.from("zz12", "hex").length, Buffer.from("ÿ", "latin1")[0], Buffer.from("hi", "utf16le").toJSON())
show(text.toString("latin1").length, Buffer.from([200, 65]).toString("ascii"), Buffer.from([104, 0, 105, 0]).toString("ucs2"))

for (const sample of ["", "a", "ab", "abc", "abcd"]) show(Buffer.from(sample).toString("base64"), Buffer.from(sample).toString("base64url"))

show(Buffer.byteLength("✓"), Buffer.byteLength("abc", "hex"), Buffer.isEncoding("UTF8"), Buffer.isEncoding("nope"))
show(Buffer.concat([Buffer.from("ab"), Buffer.from("cd")]).toString(), Buffer.concat([Buffer.from("abc")], 2).toString(), Buffer.concat([Buffer.from("a")], 3).toJSON())
show(Buffer.alloc(5, "ab").toString(), Buffer.alloc(3, 257).toJSON(), Buffer.alloc(4).fill("xy", 1).toString("hex"))

const view = text.slice(0, 5)

view[0] = 72
show(text.toString().slice(0, 5), view instanceof Buffer, text.subarray(1, 3) instanceof Buffer)
show(Buffer.from("abc").equals(Buffer.from("abc")), Buffer.compare(Buffer.from("a"), Buffer.from("b")), Buffer.from("b").compare(Buffer.from("ab")))
show(text.indexOf("llo"), text.indexOf(Buffer.from("w")), text.includes("✓"), text.indexOf("nope"), text.indexOf(0x6c))

const numbers = Buffer.alloc(16)

show(numbers.writeUInt16LE(0x1234, 0), numbers.writeInt32BE(-2, 2), numbers.writeDoubleLE(1.5, 6), numbers.writeUInt8(255, 14))
show(numbers.readUInt16LE(0), numbers.readUInt16BE(0), numbers.readInt32BE(2), numbers.readDoubleLE(6), numbers.readUint8(14), numbers.readInt8(14))

const target = Buffer.alloc(4)

show(Buffer.from("wxyz").copy(target, 1, 1), target.toString("hex"), Buffer.from("abcdef").write("XY", 2), Buffer.from(new Uint16Array([1, 2]).buffer).length)
show(Buffer.from(Buffer.from("x").toJSON()).toString(), String(Buffer.from("tostring")))

try {
  Buffer.from("x", "klingon")
} catch (error) {
  show(error.code, error.message)
}
