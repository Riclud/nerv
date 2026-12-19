import type { UiNode } from "pulsar"

export const HEADER_SIZE = 64
export const DIRECTORY_ENTRY_SIZE = 12
export const SECTION_COUNT = 28
export const MAX_DEPTH = 64
export const MAX_NODES = 16 << 20
export const MAX_TOTAL_BYTES = 64 << 20
export const ROOT = 0xffffffff

export const MAGIC = "NFB1"
export const VERSION = 1

export const FLAG_FULL = 1
export const FLAG_DELTA = 2
export const FLAG_TEMPLATED = 4
export const FLAG_CHECKSUM = 8

export const SECTION = {
  nodeID: 0,
  type: 1,
  parent: 2,
  depth: 3,
  childStart: 4,
  childCount: 5,
  child: 6,
  propStart: 7,
  propCount: 8,
  prop: 9,
  valueIndex: 10,
  valueData: 11,
  slotStart: 12,
  slotCount: 13,
  slot: 14,
  itemKeyStart: 15,
  itemKeyCount: 16,
  itemKey: 17,
  eventStart: 18,
  eventCount: 19,
  event: 20,
  key: 21,
  stringOffset: 22,
  string: 23,
  template: 24,
  dirty: 25,
  delta: 26,
  checksum: 27,
} as const

export type SectionID = (typeof SECTION)[keyof typeof SECTION]

export const VALUE_NULL = 0
export const VALUE_UNDEFINED = 1
export const VALUE_FALSE = 2
export const VALUE_TRUE = 3
export const VALUE_NUMBER = 4
export const VALUE_STRING = 5
export const VALUE_ARRAY = 6
export const VALUE_OBJECT = 7
export const VALUE_OPAQUE = 8

const MAGIC_BYTES = Uint8Array.from([0x4e, 0x46, 0x42, 0x31])

const NODE_COLUMNS: readonly SectionID[] = [
  SECTION.childStart,
  SECTION.childCount,
  SECTION.propStart,
  SECTION.propCount,
  SECTION.slotStart,
  SECTION.itemKeyStart,
  SECTION.itemKeyCount,
  SECTION.eventStart,
  SECTION.key,
  SECTION.template,
]

const numberScratch = new DataView(new ArrayBuffer(8))
const numberBytes = new Uint8Array(numberScratch.buffer)

const encodeWTF8 = (text: string): Uint8Array => {
  const bytes: number[] = []

  for (let index = 0; index < text.length; index++) {
    const first = text.charCodeAt(index)
    let code = first

    if (first >= 0xd800 && first <= 0xdbff && index + 1 < text.length) {
      const second = text.charCodeAt(index + 1)

      if (second >= 0xdc00 && second <= 0xdfff) {
        code = 0x10000 + ((first - 0xd800) << 10) + (second - 0xdc00)
        index += 1
      }
    }

    if (code < 0x80) {
      bytes.push(code)
    } else if (code < 0x800) {
      bytes.push(0xc0 | (code >> 6), 0x80 | (code & 0x3f))
    } else if (code < 0x10000) {
      bytes.push(0xe0 | (code >> 12), 0x80 | ((code >> 6) & 0x3f), 0x80 | (code & 0x3f))
    } else {
      bytes.push(
        0xf0 | (code >> 18),
        0x80 | ((code >> 12) & 0x3f),
        0x80 | ((code >> 6) & 0x3f),
        0x80 | (code & 0x3f),
      )
    }
  }

  return Uint8Array.from(bytes)
}

const isDropped = (value: unknown): boolean => {
  const kind = typeof value

  return kind === "undefined" || kind === "function" || kind === "symbol"
}

class SectionBuffer {
  private bytes: Uint8Array
  private used = 0

  constructor(capacity = 0) {
    this.bytes = new Uint8Array(capacity)
  }

  get length(): number {
    return this.used
  }

  private ensure(extra: number): void {
    const needed = this.used + extra

    if (needed <= this.bytes.length) return

    let capacity = Math.max(this.bytes.length, 16)

    while (capacity < needed) capacity *= 2

    const next = new Uint8Array(capacity)

    next.set(this.bytes.subarray(0, this.used))
    this.bytes = next
  }

  pushU8(value: number): void {
    this.ensure(1)

    this.bytes[this.used] = value & 0xff
    this.used += 1
  }

  pushU16(value: number): void {
    this.ensure(2)

    this.bytes[this.used] = value & 0xff
    this.bytes[this.used + 1] = (value >>> 8) & 0xff
    this.used += 2
  }

  pushU32(value: number): void {
    this.ensure(4)

    this.bytes[this.used] = value & 0xff
    this.bytes[this.used + 1] = (value >>> 8) & 0xff
    this.bytes[this.used + 2] = (value >>> 16) & 0xff
    this.bytes[this.used + 3] = (value >>> 24) & 0xff
    this.used += 4
  }

  pushF64(value: number): void {
    numberScratch.setFloat64(0, value, true)
    this.pushBytes(numberBytes)
  }

  pushBytes(bytes: Uint8Array): void {
    this.ensure(bytes.length)

    this.bytes.set(bytes, this.used)
    this.used += bytes.length
  }

  setU16(index: number, value: number): void {
    const at = index * 2

    this.bytes[at] = value & 0xff
    this.bytes[at + 1] = (value >>> 8) & 0xff
  }

  setU32(index: number, value: number): void {
    const at = index * 4

    this.bytes[at] = value & 0xff
    this.bytes[at + 1] = (value >>> 8) & 0xff
    this.bytes[at + 2] = (value >>> 16) & 0xff
    this.bytes[at + 3] = (value >>> 24) & 0xff
  }

  getU32(index: number): number {
    const at = index * 4
    const a = this.bytes[at] ?? 0
    const b = this.bytes[at + 1] ?? 0
    const c = this.bytes[at + 2] ?? 0
    const d = this.bytes[at + 3] ?? 0

    return (a | (b << 8) | (c << 16) | (d << 24)) >>> 0
  }

  toBytes(): Uint8Array {
    return this.bytes.slice(0, this.used)
  }
}

export class BufferWriter {
  private readonly generation: number
  private readonly sections: SectionBuffer[] = Array.from(
    { length: SECTION_COUNT },
    () => new SectionBuffer(),
  )

  private readonly stringIDs = new Map<string, number>()

  constructor(generation: number) {
    this.generation = generation >>> 0
  }

  private section(id: SectionID): SectionBuffer {
    const section = this.sections[id]

    if (section === undefined) throw new RangeError(`unknown section ${id}`)

    return section
  }

  string(text: string): number {
    const known = this.stringIDs.get(text)

    if (known !== undefined) return known

    const offsets = this.section(SECTION.stringOffset)
    const bytes = encodeWTF8(text)
    const base = offsets.length === 0 ? 0 : offsets.getU32(offsets.length / 4 - 1)
    const id = this.stringIDs.size

    if (offsets.length === 0) offsets.pushU32(0)

    offsets.pushU32(base + bytes.byteLength)
    this.section(SECTION.string).pushBytes(bytes)
    this.stringIDs.set(text, id)

    return id
  }

  private token(tag: number, payload?: (out: SectionBuffer) => void): number {
    const data = this.section(SECTION.valueData)
    const index = this.section(SECTION.valueIndex).length / 4

    this.section(SECTION.valueIndex).pushU32(data.length)
    data.pushU8(tag)
    payload?.(data)

    return index
  }

  writeNull(): number {
    return this.token(VALUE_NULL)
  }

  writeUndefined(): number {
    return this.token(VALUE_UNDEFINED)
  }

  writeBoolean(value: boolean): number {
    return this.token(value ? VALUE_TRUE : VALUE_FALSE)
  }

  writeNumber(value: number): number {
    return this.token(VALUE_NUMBER, (out) => out.pushF64(value))
  }

  writeString(text: string): number {
    const id = this.string(text)

    return this.token(VALUE_STRING, (out) => out.pushU32(id))
  }

  writeOpaque(): number {
    return this.token(VALUE_OPAQUE)
  }

  writeValue(value: unknown, depth = 0): number {
    if (depth > MAX_DEPTH) return this.writeNull()
    if (value === null) return this.writeNull()

    switch (typeof value) {
      case "undefined":
      case "function":
      case "symbol":
      case "bigint":
        return this.writeNull()
      case "boolean":
        return this.writeBoolean(value)
      case "number":
        if (!Number.isFinite(value)) return this.writeNull()

        return this.writeNumber(Object.is(value, -0) ? 0 : value)
      case "string":
        return this.writeString(value)
      case "object":
        break
    }

    const object = value as Record<string, unknown>
    const hook = object["toJSON"]

    if (typeof hook === "function") {
      const replaced: unknown = hook.call(object)

      return this.writeValue(replaced, depth + 1)
    }

    if (Array.isArray(value)) return this.writeArray(value, depth)

    return this.writeObject(Object.entries(object), depth)
  }

  writeArray(items: unknown[], depth = 0): number {
    const start = this.reserveValues(items.length)

    items.forEach((item, index) => {
      this.setValueIndex(start + index, this.writeValue(item, depth + 1))
    })

    return this.token(VALUE_ARRAY, (out) => {
      out.pushU32(start)
      out.pushU32(items.length)
    })
  }

  writeObject(entries: Array<[string, unknown]>, depth = 0): number {
    const kept = entries.filter(([, value]) => !isDropped(value))
    const start = this.reserveProps(kept.length)

    kept.forEach(([name, value], index) => {
      const key = this.string(name)
      const valueIndex = this.writeValue(value, depth + 1)

      this.setProp(start + index, key, valueIndex)
    })

    return this.token(VALUE_OBJECT, (out) => {
      out.pushU32(start)
      out.pushU32(kept.length)
    })
  }

  private reserveValues(count: number): number {
    const index = this.section(SECTION.valueIndex)
    const start = index.length / 4

    for (let offset = 0; offset < count; offset++) index.pushU32(0)

    return start
  }

  private setValueIndex(slot: number, value: number): void {
    const index = this.section(SECTION.valueIndex)
    const offset = index.getU32(value)

    index.setU32(slot, offset)
  }

  private reserveProps(count: number): number {
    const props = this.section(SECTION.prop)
    const start = props.length / 8

    for (let index = 0; index < count; index++) {
      props.pushU32(0)
      props.pushU32(0)
    }

    return start
  }

  private setProp(index: number, key: number, value: number): void {
    const props = this.section(SECTION.prop)

    props.setU32(index * 2, key)
    props.setU32(index * 2 + 1, value)
  }

  beginNode(id: number, typeID: number, parent: number, depth: number): number {
    if (depth > MAX_DEPTH) throw new RangeError(`node depth ${depth} is over the limit`)

    const index = this.section(SECTION.nodeID).length / 4

    if (index >= MAX_NODES) throw new RangeError("too many nodes")

    this.section(SECTION.nodeID).pushU32(id)
    this.section(SECTION.type).pushU32(typeID)
    this.section(SECTION.parent).pushU32(parent)
    this.section(SECTION.depth).pushU16(depth)

    for (const column of NODE_COLUMNS) this.section(column).pushU32(0)

    this.section(SECTION.slotCount).pushU16(0)
    this.section(SECTION.eventCount).pushU16(0)

    return index
  }

  setChildren(node: number, children: number[]): void {
    const column = this.section(SECTION.child)
    const start = column.length / 4

    for (const child of children) column.pushU32(child)

    this.section(SECTION.childStart).setU32(node, start)
    this.section(SECTION.childCount).setU32(node, children.length)
  }

  setProps(node: number, props: Array<[number, number]>): void {
    const column = this.section(SECTION.prop)
    const start = column.length / 8

    for (const [key, value] of props) {
      column.pushU32(key)
      column.pushU32(value)
    }

    this.section(SECTION.propStart).setU32(node, start)
    this.section(SECTION.propCount).setU32(node, props.length)
  }

  setSlots(node: number, slots: number[]): void {
    if (slots.length > 0xffff) throw new RangeError("too many slots for one node")

    const column = this.section(SECTION.slot)
    const start = column.length / 4

    for (const slot of slots) column.pushU32(slot)

    this.section(SECTION.slotStart).setU32(node, start)
    this.section(SECTION.slotCount).setU16(node, slots.length)
  }

  setItemKeys(node: number, itemKeys: number[]): void {
    const column = this.section(SECTION.itemKey)
    const start = column.length / 4

    for (const itemKey of itemKeys) column.pushU32(itemKey)

    this.section(SECTION.itemKeyStart).setU32(node, start)
    this.section(SECTION.itemKeyCount).setU32(node, itemKeys.length)
  }

  setEvents(node: number, events: number[]): void {
    if (events.length > 0xffff) throw new RangeError("too many events for one node")

    const column = this.section(SECTION.event)
    const start = column.length / 4

    for (const event of events) column.pushU32(event)

    this.section(SECTION.eventStart).setU32(node, start)
    this.section(SECTION.eventCount).setU16(node, events.length)
  }

  setKey(node: number, key: number): void {
    this.section(SECTION.key).setU32(node, key)
  }

  setTemplate(node: number, template: number): void {
    this.section(SECTION.template).setU32(node, template)
  }

  finish(): Uint8Array {
    const nodeCount = this.section(SECTION.nodeID).length / 4
    const propCount = this.section(SECTION.prop).length / 8
    const valueCount = this.section(SECTION.valueIndex).length / 4
    const stringCount = Math.max(0, this.section(SECTION.stringOffset).length / 4 - 1)
    const stringBytes = this.section(SECTION.string).length
    const itemKeyCount = this.section(SECTION.itemKey).length / 4
    const eventCount = this.section(SECTION.event).length / 4
    const slotCount = this.section(SECTION.slot).length / 4

    const chunks: Uint8Array[] = []
    const entries: number[] = []

    let offset = HEADER_SIZE

    for (const section of this.sections) {
      const length = section.length
      const start = length === 0 ? 0 : offset

      entries.push(start, length, length)

      if (length === 0) continue

      chunks.push(section.toBytes())
      offset += length
    }

    const directoryOffset = offset
    const totalBytes = directoryOffset + SECTION_COUNT * DIRECTORY_ENTRY_SIZE

    if (totalBytes > MAX_TOTAL_BYTES) throw new RangeError("the buffer is over the size limit")

    const out = new Uint8Array(totalBytes)
    const view = new DataView(out.buffer)

    out.set(MAGIC_BYTES, 0)
    view.setUint16(4, VERSION, true)
    view.setUint16(6, FLAG_FULL, true)
    view.setUint32(8, this.generation, true)
    view.setUint32(12, nodeCount, true)
    view.setUint32(16, nodeCount, true)
    view.setUint32(20, propCount, true)
    view.setUint32(24, valueCount, true)
    view.setUint32(28, stringCount, true)
    view.setUint32(32, stringBytes, true)
    view.setUint32(36, itemKeyCount, true)
    view.setUint32(40, eventCount, true)
    view.setUint32(44, slotCount, true)
    view.setUint32(48, 0, true)
    view.setUint32(52, 0, true)
    view.setUint32(56, directoryOffset, true)
    view.setUint32(60, totalBytes, true)

    let at = HEADER_SIZE

    for (const chunk of chunks) {
      out.set(chunk, at)
      at += chunk.length
    }

    entries.forEach((entry, index) => view.setUint32(directoryOffset + index * 4, entry, true))

    return out
  }
}

const keyStringID = (writer: BufferWriter, value: unknown): number => {
  if (typeof value === "string") return writer.string(value)
  if (typeof value === "number") return writer.string(String(value))

  return 0
}

const itemKeyStringID = (writer: BufferWriter, value: unknown, index: number): number => {
  if (typeof value === "string") return writer.string(value)
  if (typeof value === "number") return writer.string(String(value))

  return writer.string(String(index))
}

export const fromUiNodes = (nodes: UiNode[], generation: number): Uint8Array => {
  const writer = new BufferWriter(generation)

  const writeNode = (node: UiNode, parent: number, depth: number): number => {
    const index = writer.beginNode(node.id, writer.string(node.type), parent, depth)
    const props = node.props ?? {}
    const entries: Array<[number, number]> = []
    const itemKeys: number[] = []

    let key = 0

    for (const name of Object.keys(props)) {
      const value = props[name]

      if (isDropped(value)) continue

      entries.push([writer.string(name), writer.writeValue(value)])

      if (name === "key") key = keyStringID(writer, value)

      if (name === "itemKeys" && Array.isArray(value)) {
        value.forEach((entry, position) => itemKeys.push(itemKeyStringID(writer, entry, position)))
      }
    }

    writer.setProps(index, entries)
    writer.setKey(index, key)
    writer.setItemKeys(index, itemKeys)

    const slots = (node.slots ?? []).filter((slot) => typeof slot === "string")

    writer.setSlots(index, slots.map((slot) => writer.string(slot)))

    const events = (node.events ?? []).filter((event) => typeof event === "string")

    writer.setEvents(index, events.map((event) => writer.string(event)))

    const children = node.children ?? []

    writer.setChildren(index, children.map((child) => writeNode(child, index, depth + 1)))

    return index
  }

  for (const node of nodes) writeNode(node, ROOT, 0)

  return writer.finish()
}
