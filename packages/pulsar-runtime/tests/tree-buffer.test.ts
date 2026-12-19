import { describe, expect, test } from "bun:test"
import type { UiNode } from "pulsar"
import {
  FLAG_FULL,
  MAGIC,
  ROOT,
  SECTION,
  SECTION_COUNT,
  VALUE_ARRAY,
  VALUE_FALSE,
  VALUE_NULL,
  VALUE_NUMBER,
  VALUE_OBJECT,
  VALUE_STRING,
  VALUE_TRUE,
  VERSION,
  fromUiNodes,
} from "../src/runtime/tree-buffer.ts"

const decoder = new TextDecoder()

interface ReadValue {
  tag: number
  number: number
  stringID: number
  start: number
  count: number
}

class Reader {
  readonly bytes: Uint8Array
  private readonly view: DataView

  constructor(bytes: Uint8Array) {
    this.bytes = bytes
    this.view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength)
  }

  get magic(): string {
    return decoder.decode(this.bytes.subarray(0, 4))
  }

  get version(): number {
    return this.view.getUint16(4, true)
  }

  get flags(): number {
    return this.view.getUint16(6, true)
  }

  get generation(): number {
    return this.view.getUint32(8, true)
  }

  get nodeCount(): number {
    return this.view.getUint32(12, true)
  }

  get nodeCapacity(): number {
    return this.view.getUint32(16, true)
  }

  get propCount(): number {
    return this.view.getUint32(20, true)
  }

  get valueCount(): number {
    return this.view.getUint32(24, true)
  }

  get stringCount(): number {
    return this.view.getUint32(28, true)
  }

  get stringBytes(): number {
    return this.view.getUint32(32, true)
  }

  get itemKeyCount(): number {
    return this.view.getUint32(36, true)
  }

  get eventCount(): number {
    return this.view.getUint32(40, true)
  }

  get slotCount(): number {
    return this.view.getUint32(44, true)
  }

  get directoryOffset(): number {
    return this.view.getUint32(56, true)
  }

  get totalBytes(): number {
    return this.view.getUint32(60, true)
  }

  entry(section: number): { offset: number; length: number; capacity: number } {
    const at = this.directoryOffset + section * 12

    return {
      offset: this.view.getUint32(at, true),
      length: this.view.getUint32(at + 4, true),
      capacity: this.view.getUint32(at + 8, true),
    }
  }

  u32(section: number, index: number): number {
    return this.view.getUint32(this.entry(section).offset + index * 4, true)
  }

  u16(section: number, index: number): number {
    return this.view.getUint16(this.entry(section).offset + index * 2, true)
  }

  stringBytesAt(id: number): Uint8Array {
    const table = this.entry(SECTION.string)
    const start = this.u32(SECTION.stringOffset, id)
    const end = this.u32(SECTION.stringOffset, id + 1)

    return this.bytes.subarray(table.offset + start, table.offset + end)
  }

  string(id: number): string {
    return decoder.decode(this.stringBytesAt(id))
  }

  range(section: number, startSection: number, countSection: number, node: number, short = false): number[] {
    const start = this.u32(startSection, node)
    const count = short ? this.u16(countSection, node) : this.u32(countSection, node)
    const out: number[] = []

    for (let index = 0; index < count; index++) out.push(this.u32(section, start + index))

    return out
  }

  children(node: number): number[] {
    return this.range(SECTION.child, SECTION.childStart, SECTION.childCount, node)
  }

  slots(node: number): number[] {
    return this.range(SECTION.slot, SECTION.slotStart, SECTION.slotCount, node, true)
  }

  itemKeys(node: number): number[] {
    return this.range(SECTION.itemKey, SECTION.itemKeyStart, SECTION.itemKeyCount, node)
  }

  events(node: number): number[] {
    return this.range(SECTION.event, SECTION.eventStart, SECTION.eventCount, node, true)
  }

  prop(index: number): [number, number] {
    return [this.u32(SECTION.prop, index * 2), this.u32(SECTION.prop, index * 2 + 1)]
  }

  props(node: number): Array<[number, number]> {
    const start = this.u32(SECTION.propStart, node)
    const count = this.u32(SECTION.propCount, node)
    const out: Array<[number, number]> = []

    for (let index = 0; index < count; index++) out.push(this.prop(start + index))

    return out
  }

  propByName(node: number, name: string): ReadValue | null {
    for (const [key, value] of this.props(node)) {
      if (this.string(key) === name) return this.value(value)
    }

    return null
  }

  key(node: number): number {
    return this.u32(SECTION.key, node)
  }

  typeName(node: number): string {
    return this.string(this.u32(SECTION.type, node))
  }

  value(index: number): ReadValue {
    const data = this.entry(SECTION.valueData)
    const at = data.offset + this.u32(SECTION.valueIndex, index)
    const tag = this.bytes[at] ?? 0
    const found: ReadValue = { tag, number: 0, stringID: 0, start: 0, count: 0 }

    if (tag === VALUE_NUMBER) found.number = this.view.getFloat64(at + 1, true)
    if (tag === VALUE_STRING) found.stringID = this.view.getUint32(at + 1, true)

    if (tag === VALUE_ARRAY || tag === VALUE_OBJECT) {
      found.start = this.view.getUint32(at + 1, true)
      found.count = this.view.getUint32(at + 5, true)
    }

    return found
  }
}

describe("the NFB1 writer", () => {
  test("round-trips a small tree", () => {
    const child: UiNode = {
      id: 2,
      type: "text",
      props: { key: "t0", text: "Title" },
      events: ["change"],
    }
    const root: UiNode = {
      id: 1,
      type: "column",
      props: { key: "root", gap: 8 },
      slots: ["main"],
      events: ["click"],
      children: [child],
    }

    const buffer = new Reader(fromUiNodes([root], 7))

    expect(buffer.generation).toBe(7)
    expect(buffer.nodeCount).toBe(2)

    expect(buffer.u32(SECTION.nodeID, 0)).toBe(1)
    expect(buffer.u32(SECTION.nodeID, 1)).toBe(2)
    expect(buffer.u32(SECTION.parent, 0)).toBe(ROOT)
    expect(buffer.u32(SECTION.parent, 1)).toBe(0)

    expect(buffer.u16(SECTION.depth, 0)).toBe(0)
    expect(buffer.u16(SECTION.depth, 1)).toBe(1)

    expect(buffer.children(0)).toEqual([1])
    expect(buffer.children(1)).toEqual([])

    expect(buffer.typeName(0)).toBe("column")
    expect(buffer.typeName(1)).toBe("text")

    expect(buffer.slots(0).map((id) => buffer.string(id))).toEqual(["main"])
    expect(buffer.slots(1)).toEqual([])

    expect(buffer.events(0).map((id) => buffer.string(id))).toEqual(["click"])
    expect(buffer.events(1).map((id) => buffer.string(id))).toEqual(["change"])

    expect(buffer.string(buffer.key(0))).toBe("root")
    expect(buffer.string(buffer.key(1))).toBe("t0")

    expect(buffer.props(0).map(([id]) => buffer.string(id))).toEqual(["key", "gap"])
    expect(buffer.propByName(0, "gap")?.tag).toBe(VALUE_NUMBER)
    expect(buffer.propByName(0, "gap")?.number).toBe(8)
    expect(buffer.string(buffer.propByName(0, "key")!.stringID)).toBe("root")
    expect(buffer.string(buffer.propByName(1, "text")!.stringID)).toBe("Title")
  })

  test("writes nested prop values", () => {
    const node: UiNode = {
      id: 1,
      type: "row",
      props: { nested: { a: [1, true, null], off: false, nothing: null } },
    }

    const buffer = new Reader(fromUiNodes([node], 1))
    const nested = buffer.propByName(0, "nested")!

    expect(nested.tag).toBe(VALUE_OBJECT)
    expect(nested.count).toBe(3)

    const first = buffer.prop(nested.start)

    expect(buffer.string(first[0])).toBe("a")

    const array = buffer.value(first[1])

    expect(array.tag).toBe(VALUE_ARRAY)
    expect(array.count).toBe(3)
    expect(buffer.value(array.start).tag).toBe(VALUE_NUMBER)
    expect(buffer.value(array.start).number).toBe(1)
    expect(buffer.value(array.start + 1).tag).toBe(VALUE_TRUE)
    expect(buffer.value(array.start + 2).tag).toBe(VALUE_NULL)

    const second = buffer.prop(nested.start + 1)

    expect(buffer.string(second[0])).toBe("off")
    expect(buffer.value(second[1]).tag).toBe(VALUE_FALSE)

    const third = buffer.prop(nested.start + 2)

    expect(buffer.string(third[0])).toBe("nothing")
    expect(buffer.value(third[1]).tag).toBe(VALUE_NULL)
  })

  test("keeps a lone surrogate key as WTF-8 and distinct", () => {
    const buffer = new Reader(
      fromUiNodes(
        [
          { id: 1, type: "text", props: { key: "\ud800" } },
          { id: 2, type: "text", props: { key: "\udc00" } },
        ],
        1,
      ),
    )
    const first = buffer.key(0)
    const second = buffer.key(1)

    expect(first).not.toBe(second)
    expect(Array.from(buffer.stringBytesAt(first))).toEqual([0xed, 0xa0, 0x80])
    expect(Array.from(buffer.stringBytesAt(second))).toEqual([0xed, 0xb0, 0x80])
    expect(buffer.propByName(0, "key")!.stringID).toBe(first)
    expect(buffer.propByName(1, "key")!.stringID).toBe(second)
  })

  test("deduplicates strings", () => {
    const buffer = new Reader(
      fromUiNodes(
        [
          { id: 1, type: "text", props: { text: "same" } },
          { id: 2, type: "text", props: { text: "same" } },
        ],
        1,
      ),
    )

    expect(buffer.u32(SECTION.type, 0)).toBe(buffer.u32(SECTION.type, 1))
    expect(buffer.propByName(0, "text")!.stringID).toBe(buffer.propByName(1, "text")!.stringID)
    expect(buffer.stringCount).toBe(2)
  })

  test("lifts itemKeys into its column and keeps the prop", () => {
    const buffer = new Reader(fromUiNodes([{ id: 1, type: "list", props: { itemKeys: [7, "b", null] } }], 1))
    const lifted = buffer.itemKeys(0).map((id) => buffer.string(id))

    expect(lifted).toEqual(["7", "b", "2"])
    expect(buffer.propByName(0, "itemKeys")?.tag).toBe(VALUE_ARRAY)
  })

  test("writes a thousand nodes in pre-order", () => {
    const root: UiNode = { id: 0, type: "column", props: {}, children: [] }

    const queue: UiNode[] = [root]

    let created = 1
    let cursor = 0

    while (created < 1000) {
      const parent = queue[cursor]!
      const children = parent.children ?? []

      cursor += 1

      while (children.length < 4 && created < 1000) {
        const child: UiNode = { id: 0, type: "text", props: { index: created }, children: [] }

        children.push(child)
        queue.push(child)
        created += 1
      }
    }

    let nextID = 1

    const assign = (node: UiNode): void => {
      for (const child of node.children ?? []) assign(child)

      node.id = nextID
      nextID += 1
    }

    assign(root)

    const preOrder: number[] = []

    const flatten = (node: UiNode): void => {
      preOrder.push(node.id)

      for (const child of node.children ?? []) flatten(child)
    }

    flatten(root)

    const buffer = new Reader(fromUiNodes([root], 3))

    expect(preOrder.length).toBe(1000)
    expect(buffer.nodeCount).toBe(1000)
    expect(buffer.u32(SECTION.nodeID, 999)).toBe(preOrder[999]!)

    for (let index = 1; index < buffer.nodeCount; index++) {
      const parent = buffer.u32(SECTION.parent, index)

      expect(parent).toBeLessThan(index)
      expect(buffer.u16(SECTION.depth, index)).toBe(buffer.u16(SECTION.depth, parent) + 1)
    }

    const ids: number[] = []

    for (let index = 0; index < buffer.nodeCount; index++) ids.push(buffer.u32(SECTION.nodeID, index))

    expect(ids).toEqual(preOrder)
  })

  test("writes the NFB1 header and directory", () => {
    const bytes = fromUiNodes([{ id: 1, type: "text", props: { text: "Title" }, events: ["click"] }], 42)
    const buffer = new Reader(bytes)

    expect(buffer.magic).toBe(MAGIC)
    expect(buffer.version).toBe(VERSION)
    expect(buffer.flags).toBe(FLAG_FULL)
    expect(buffer.generation).toBe(42)
    expect(buffer.nodeCount).toBe(1)
    expect(buffer.nodeCapacity).toBe(1)
    expect(buffer.totalBytes).toBe(bytes.byteLength)

    expect(buffer.propCount).toBe(1)
    expect(buffer.valueCount).toBe(1)
    expect(buffer.stringCount).toBe(3)
    expect(buffer.eventCount).toBe(1)
    expect(buffer.slotCount).toBe(0)

    for (let section = 0; section < SECTION_COUNT; section++) {
      const entry = buffer.entry(section)

      expect(entry.length).toBeLessThanOrEqual(entry.capacity)
      expect(entry.offset + entry.length).toBeLessThanOrEqual(buffer.totalBytes)
    }
  })

  test("writes an empty buffer", () => {
    const bytes = fromUiNodes([], 0)
    const buffer = new Reader(bytes)

    expect(buffer.nodeCount).toBe(0)
    expect(buffer.stringCount).toBe(0)
    expect(buffer.totalBytes).toBe(bytes.byteLength)
  })
})
