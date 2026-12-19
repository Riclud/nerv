//! The flat tree buffer (NFB1): the UI tree as columns, so Rust reads it
//! without building a value graph. The JS writer fills it; this side validates
//! and reads it. See docs/optimization-plans.md, project F.

use std::fmt;

pub const MAGIC: [u8; 4] = *b"NFB1";
pub const VERSION: u16 = 1;
pub const HEADER_SIZE: usize = 64;
pub const DIRECTORY_ENTRY_SIZE: usize = 12;
pub const MAX_DEPTH: u16 = 64;
pub const ROOT: u32 = u32::MAX;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Section {
    NodeID = 0,
    Type = 1,
    Parent = 2,
    Depth = 3,
    ChildStart = 4,
    ChildCount = 5,
    Child = 6,
    PropStart = 7,
    PropCount = 8,
    Prop = 9,
    ValueIndex = 10,
    ValueData = 11,
    SlotStart = 12,
    SlotCount = 13,
    Slot = 14,
    ItemKeyStart = 15,
    ItemKeyCount = 16,
    ItemKey = 17,
    EventStart = 18,
    EventCount = 19,
    Event = 20,
    Key = 21,
    StringOffset = 22,
    String = 23,
    Template = 24,
    Dirty = 25,
    Delta = 26,
    Checksum = 27,
}

const SECTION_COUNT: usize = 28;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BufferError {
    TooShort,
    BadMagic,
    BadVersion,
    BadDirectory,
    BadRange,
    BadString,
    BadParent,
    BadDepth,
    BadValue,
}

impl fmt::Display for BufferError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            Self::TooShort => "the buffer is shorter than its header",
            Self::BadMagic => "not an NFB1 buffer",
            Self::BadVersion => "unsupported NFB1 version",
            Self::BadDirectory => "the section directory is out of range",
            Self::BadRange => "a column range is out of bounds",
            Self::BadString => "the string table is malformed",
            Self::BadParent => "a node's parent is not before it",
            Self::BadDepth => "a node is deeper than the limit",
            Self::BadValue => "a tagged value is malformed",
        };

        formatter.write_str(text)
    }
}

impl std::error::Error for BufferError {}

#[derive(Clone, Copy, Debug, Default)]
struct Header {
    generation: u32,
    node_count: u32,
    prop_count: u32,
    value_count: u32,
    string_count: u32,
    string_bytes: u32,
    item_key_count: u32,
    event_count: u32,
    slot_count: u32,
    delta_count: u32,
    template_count: u32,
    directory_offset: u32,
    total_bytes: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Value {
    Null,
    Undefined,
    Bool(bool),
    Number(f64),
    String(u32),
    Array { start: u32, len: u32 },
    Object { start: u32, count: u32 },
    Opaque,
}

#[derive(Clone, Copy)]
struct Column<'a> {
    bytes: &'a [u8],
}

impl<'a> Column<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes }
    }

    fn len(&self) -> usize {
        self.bytes.len() / 4
    }

    fn get(&self, index: u32) -> Result<u32, BufferError> {
        let at = index as usize * 4;
        let chunk = self.bytes.get(at..at + 4).ok_or(BufferError::BadRange)?;

        Ok(u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]))
    }
}

#[derive(Clone, Copy)]
struct ShortColumn<'a> {
    bytes: &'a [u8],
}

impl<'a> ShortColumn<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes }
    }

    fn get(&self, index: u32) -> Result<u16, BufferError> {
        let at = index as usize * 2;
        let chunk = self.bytes.get(at..at + 2).ok_or(BufferError::BadRange)?;

        Ok(u16::from_le_bytes([chunk[0], chunk[1]]))
    }
}

#[derive(Clone, Copy)]
pub struct U32Range<'a> {
    column: Column<'a>,
    start: u32,
    len: u32,
}

impl Iterator for U32Range<'_> {
    type Item = u32;

    fn next(&mut self) -> Option<u32> {
        if self.len == 0 {
            return None;
        }

        let value = self.column.get(self.start).ok()?;

        self.start += 1;
        self.len -= 1;

        Some(value)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.len as usize, Some(self.len as usize))
    }
}

impl ExactSizeIterator for U32Range<'_> {}

#[derive(Clone, Copy)]
pub struct PropRange<'a> {
    column: Column<'a>,
    start: u32,
    len: u32,
}

impl Iterator for PropRange<'_> {
    type Item = (u32, u32);

    fn next(&mut self) -> Option<(u32, u32)> {
        if self.len == 0 {
            return None;
        }

        let key = self.column.get(self.start * 2).ok()?;
        let value = self.column.get(self.start * 2 + 1).ok()?;

        self.start += 1;
        self.len -= 1;

        Some((key, value))
    }
}

pub struct TreeBuffer<'a> {
    data: &'a [u8],
    header: Header,
}

impl<'a> TreeBuffer<'a> {
    pub fn parse(data: &'a [u8]) -> Result<Self, BufferError> {
        if data.len() < HEADER_SIZE {
            return Err(BufferError::TooShort);
        }

        if data[0..4] != MAGIC {
            return Err(BufferError::BadMagic);
        }

        if u16::from_le_bytes([data[4], data[5]]) != VERSION {
            return Err(BufferError::BadVersion);
        }

        let header = Header {
            generation: u32_at(data, 8),
            node_count: u32_at(data, 12),
            prop_count: u32_at(data, 20),
            value_count: u32_at(data, 24),
            string_count: u32_at(data, 28),
            string_bytes: u32_at(data, 32),
            item_key_count: u32_at(data, 36),
            event_count: u32_at(data, 40),
            slot_count: u32_at(data, 44),
            delta_count: u32_at(data, 48),
            template_count: u32_at(data, 52),
            directory_offset: u32_at(data, 56),
            total_bytes: u32_at(data, 60),
        };

        let total = header.total_bytes as usize;

        if total < HEADER_SIZE || total > data.len() {
            return Err(BufferError::TooShort);
        }

        let directory_end = header.directory_offset as usize + SECTION_COUNT * DIRECTORY_ENTRY_SIZE;

        if directory_end > total {
            return Err(BufferError::BadDirectory);
        }

        let buffer = Self {
            data: &data[..total],
            header,
        };

        buffer.validate()?;

        Ok(buffer)
    }

    pub fn node_count(&self) -> u32 {
        self.header.node_count
    }

    pub fn string_count(&self) -> u32 {
        self.header.string_count
    }

    pub fn prop_count(&self) -> u32 {
        self.header.prop_count
    }

    pub fn value_count(&self) -> u32 {
        self.header.value_count
    }

    pub fn generation(&self) -> u32 {
        self.header.generation
    }

    pub fn id(&self, node: u32) -> Result<u32, BufferError> {
        self.u32_column(Section::NodeID)?.get(node)
    }

    pub fn type_id(&self, node: u32) -> Result<u32, BufferError> {
        self.u32_column(Section::Type)?.get(node)
    }

    pub fn depth(&self, node: u32) -> Result<u16, BufferError> {
        let column = ShortColumn::new(self.section(Section::Depth)?);

        column.get(node)
    }

    pub fn parent(&self, node: u32) -> Result<Option<u32>, BufferError> {
        let parent = self.u32_column(Section::Parent)?.get(node)?;

        Ok(if parent == ROOT { None } else { Some(parent) })
    }

    pub fn children(&self, node: u32) -> Result<U32Range<'a>, BufferError> {
        self.range(Section::Child, Section::ChildStart, node, Section::ChildCount)
    }

    pub fn props(&self, node: u32) -> Result<PropRange<'a>, BufferError> {
        let start = self.u32_column(Section::PropStart)?.get(node)?;
        let len = self.u32_column(Section::PropCount)?.get(node)?;

        Ok(PropRange {
            column: self.u32_column(Section::Prop)?,
            start,
            len,
        })
    }

    pub fn slots(&self, node: u32) -> Result<U32Range<'a>, BufferError> {
        self.range(Section::Slot, Section::SlotStart, node, Section::SlotCount)
    }

    pub fn item_keys(&self, node: u32) -> Result<U32Range<'a>, BufferError> {
        self.range(Section::ItemKey, Section::ItemKeyStart, node, Section::ItemKeyCount)
    }

    pub fn events(&self, node: u32) -> Result<U32Range<'a>, BufferError> {
        self.range(Section::Event, Section::EventStart, node, Section::EventCount)
    }

    pub fn key(&self, node: u32) -> Result<u32, BufferError> {
        self.u32_column(Section::Key)?.get(node)
    }

    pub fn template(&self, node: u32) -> Result<u32, BufferError> {
        self.u32_column(Section::Template)?.get(node)
    }

    pub fn string(&self, id: u32) -> Result<&'a [u8], BufferError> {
        if id >= self.header.string_count {
            return Err(BufferError::BadString);
        }

        let offsets = self.u32_column(Section::StringOffset)?;
        let start = offsets.get(id)? as usize;
        let end = offsets.get(id + 1)? as usize;

        if start > end {
            return Err(BufferError::BadString);
        }

        self.section(Section::String)?
            .get(start..end)
            .ok_or(BufferError::BadString)
    }

    pub fn value(&self, index: u32) -> Result<Value, BufferError> {
        if index >= self.header.value_count {
            return Err(BufferError::BadValue);
        }

        let offset = self.u32_column(Section::ValueIndex)?.get(index)? as usize;
        let data = self.section(Section::ValueData)?;
        let tag = *data.get(offset).ok_or(BufferError::BadValue)?;
        let rest = &data[offset + 1..];

        let value = match tag {
            0 => Value::Null,
            1 => Value::Undefined,
            2 => Value::Bool(false),
            3 => Value::Bool(true),
            4 => {
                let chunk = rest.get(..8).ok_or(BufferError::BadValue)?;
                let mut bytes = [0u8; 8];

                bytes.copy_from_slice(chunk);
                Value::Number(f64::from_le_bytes(bytes))
            }
            5 => Value::String(u32_from(rest, 0)?),
            6 => Value::Array {
                start: u32_from(rest, 0)?,
                len: u32_from(rest, 4)?,
            },
            7 => Value::Object {
                start: u32_from(rest, 0)?,
                count: u32_from(rest, 4)?,
            },
            8 => Value::Opaque,
            _ => return Err(BufferError::BadValue),
        };

        Ok(value)
    }

    fn range(
        &self,
        entries: Section,
        starts: Section,
        node: u32,
        counts: Section,
    ) -> Result<U32Range<'a>, BufferError> {
        let start = self.u32_column(starts)?.get(node)?;
        let len = match counts {
            Section::SlotCount | Section::EventCount => {
                ShortColumn::new(self.section(counts)?).get(node)? as u32
            }
            _ => self.u32_column(counts)?.get(node)?,
        };

        Ok(U32Range {
            column: self.u32_column(entries)?,
            start,
            len,
        })
    }

    fn section(&self, section: Section) -> Result<&'a [u8], BufferError> {
        let entry = self.directory_entry(section)?;
        let start = entry.0 as usize;
        let end = start + entry.1 as usize;

        self.data.get(start..end).ok_or(BufferError::BadDirectory)
    }

    fn u32_column(&self, section: Section) -> Result<Column<'a>, BufferError> {
        Ok(Column::new(self.section(section)?))
    }

    fn directory_entry(&self, section: Section) -> Result<(u32, u32, u32), BufferError> {
        let at = self.header.directory_offset as usize + section as usize * DIRECTORY_ENTRY_SIZE;
        let entry = self
            .data
            .get(at..at + DIRECTORY_ENTRY_SIZE)
            .ok_or(BufferError::BadDirectory)?;

        Ok((u32_from(entry, 0)?, u32_from(entry, 4)?, u32_from(entry, 8)?))
    }

    fn validate(&self) -> Result<(), BufferError> {
        for index in 0..SECTION_COUNT {
            let section = section_at(index)?;
            let (offset, length, capacity) = self.directory_entry(section)?;

            if length > capacity || offset as usize + length as usize > self.data.len() {
                return Err(BufferError::BadDirectory);
            }
        }

        let columns = [
            (Section::NodeID, 4),
            (Section::Type, 4),
            (Section::Parent, 4),
            (Section::Depth, 2),
            (Section::ChildStart, 4),
            (Section::ChildCount, 4),
            (Section::PropStart, 4),
            (Section::PropCount, 4),
            (Section::SlotStart, 4),
            (Section::SlotCount, 2),
            (Section::ItemKeyStart, 4),
            (Section::ItemKeyCount, 4),
            (Section::EventStart, 4),
            (Section::EventCount, 2),
            (Section::Key, 4),
            (Section::Template, 4),
        ];

        for (section, size) in columns {
            let length = self.section(section)?.len();

            if length > 0 && length < self.header.node_count as usize * size {
                return Err(BufferError::BadRange);
            }
        }

        self.validate_nodes()?;
        self.validate_strings()?;
        self.validate_values()?;

        Ok(())
    }

    fn validate_nodes(&self) -> Result<(), BufferError> {
        let strings = self.header.string_count;

        for node in 0..self.header.node_count {
            let parent = self.u32_column(Section::Parent)?.get(node)?;

            if parent != ROOT && parent >= node {
                return Err(BufferError::BadParent);
            }

            if self.depth(node)? > MAX_DEPTH {
                return Err(BufferError::BadDepth);
            }

            let children = self.children(node)?;
            let slots = self.slots(node)?;
            let item_keys = self.item_keys(node)?;
            let events = self.events(node)?;

            for child in children {
                if child >= self.header.node_count {
                    return Err(BufferError::BadRange);
                }
            }

            for slot in slots.chain(item_keys).chain(events) {
                if slot >= strings {
                    return Err(BufferError::BadString);
                }
            }

            let key = self.key(node)?;

            if key != 0 && key >= strings {
                return Err(BufferError::BadString);
            }

            let template = self.template(node)?;

            if template != 0 && template >= self.header.template_count {
                return Err(BufferError::BadRange);
            }

            for (prop_key, value) in self.props(node)? {
                if prop_key >= strings {
                    return Err(BufferError::BadString);
                }

                if value >= self.header.value_count {
                    return Err(BufferError::BadValue);
                }
            }
        }

        let expected_dirty = (self.header.node_count as usize).div_ceil(64) * 8;
        let dirty = self.section(Section::Dirty)?.len();

        if dirty > 0 && dirty < expected_dirty {
            return Err(BufferError::BadRange);
        }

        Ok(())
    }

    fn validate_strings(&self) -> Result<(), BufferError> {
        if self.header.string_count == 0 {
            return Ok(());
        }

        let offsets = self.u32_column(Section::StringOffset)?;

        if offsets.len() < self.header.string_count as usize + 1 {
            return Err(BufferError::BadString);
        }

        let mut previous = 0;

        for index in 0..=self.header.string_count {
            let offset = offsets.get(index)?;

            if index > 0 && offset < previous {
                return Err(BufferError::BadString);
            }

            previous = offset;
        }

        if previous != self.header.string_bytes {
            return Err(BufferError::BadString);
        }

        if self.section(Section::String)?.len() < self.header.string_bytes as usize {
            return Err(BufferError::BadString);
        }

        Ok(())
    }

    fn validate_values(&self) -> Result<(), BufferError> {
        for index in 0..self.header.value_count {
            self.value(index)?;
        }

        Ok(())
    }
}

fn section_at(index: usize) -> Result<Section, BufferError> {
    let section = match index {
        0 => Section::NodeID,
        1 => Section::Type,
        2 => Section::Parent,
        3 => Section::Depth,
        4 => Section::ChildStart,
        5 => Section::ChildCount,
        6 => Section::Child,
        7 => Section::PropStart,
        8 => Section::PropCount,
        9 => Section::Prop,
        10 => Section::ValueIndex,
        11 => Section::ValueData,
        12 => Section::SlotStart,
        13 => Section::SlotCount,
        14 => Section::Slot,
        15 => Section::ItemKeyStart,
        16 => Section::ItemKeyCount,
        17 => Section::ItemKey,
        18 => Section::EventStart,
        19 => Section::EventCount,
        20 => Section::Event,
        21 => Section::Key,
        22 => Section::StringOffset,
        23 => Section::String,
        24 => Section::Template,
        25 => Section::Dirty,
        26 => Section::Delta,
        27 => Section::Checksum,
        _ => return Err(BufferError::BadDirectory),
    };

    Ok(section)
}

fn u32_at(data: &[u8], at: usize) -> u32 {
    let chunk = &data[at..at + 4];

    u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]])
}

fn u32_from(data: &[u8], at: usize) -> Result<u32, BufferError> {
    let chunk = data.get(at..at + 4).ok_or(BufferError::BadValue)?;

    Ok(u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Writer {
        columns: [Vec<u8>; SECTION_COUNT],
    }

    impl Writer {
        fn new() -> Self {
            Self {
                columns: std::array::from_fn(|_| Vec::new()),
            }
        }

        fn push_u32(&mut self, section: Section, value: u32) {
            self.columns[section as usize].extend_from_slice(&value.to_le_bytes());
        }

        fn push_u16(&mut self, section: Section, value: u16) {
            self.columns[section as usize].extend_from_slice(&value.to_le_bytes());
        }

        fn get_u32(&self, section: Section, index: usize) -> u32 {
            let bytes = &self.columns[section as usize][index * 4..index * 4 + 4];

            u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
        }

        fn set_u32(&mut self, section: Section, index: u32, value: u32) {
            let at = index as usize * 4;

            self.columns[section as usize][at..at + 4].copy_from_slice(&value.to_le_bytes());
        }

        fn set_u16(&mut self, section: Section, index: u32, value: u16) {
            let at = index as usize * 2;

            self.columns[section as usize][at..at + 2].copy_from_slice(&value.to_le_bytes());
        }

        fn node_count(&self) -> u32 {
            (self.columns[Section::NodeID as usize].len() / 4) as u32
        }

        fn string_count(&self) -> u32 {
            (self.columns[Section::StringOffset as usize].len() / 4).saturating_sub(1) as u32
        }

        fn string(&mut self, bytes: &[u8]) -> u32 {
            for id in 0..self.string_count() {
                let start = self.get_u32(Section::StringOffset, id as usize) as usize;
                let end = self.get_u32(Section::StringOffset, id as usize + 1) as usize;

                if &self.columns[Section::String as usize][start..end] == bytes {
                    return id;
                }
            }

            if self.columns[Section::StringOffset as usize].is_empty() {
                self.push_u32(Section::StringOffset, 0);
            }

            let base = self.columns[Section::String as usize].len() as u32;
            let last = self.get_u32(Section::StringOffset, self.string_count() as usize);

            self.push_u32(Section::StringOffset, last.max(base) + bytes.len() as u32);
            self.columns[Section::String as usize].extend_from_slice(bytes);

            self.string_count() - 1
        }

        fn value(&mut self, token: &[u8]) -> u32 {
            let offset = self.columns[Section::ValueData as usize].len() as u32;

            self.push_u32(Section::ValueIndex, offset);
            self.columns[Section::ValueData as usize].extend_from_slice(token);

            (self.columns[Section::ValueIndex as usize].len() / 4) as u32 - 1
        }

        fn null_value(&mut self) -> u32 {
            self.value(&[0])
        }

        fn bool_value(&mut self, flag: bool) -> u32 {
            self.value(&[if flag { 3 } else { 2 }])
        }

        fn number_value(&mut self, number: f64) -> u32 {
            let mut token = vec![4];

            token.extend_from_slice(&number.to_le_bytes());
            self.value(&token)
        }

        fn string_value(&mut self, id: u32) -> u32 {
            let mut token = vec![5];

            token.extend_from_slice(&id.to_le_bytes());
            self.value(&token)
        }

        fn array_value(&mut self, start: u32, len: u32) -> u32 {
            let mut token = vec![6];

            token.extend_from_slice(&start.to_le_bytes());
            token.extend_from_slice(&len.to_le_bytes());
            self.value(&token)
        }

        fn object_value(&mut self, start: u32, count: u32) -> u32 {
            let mut token = vec![7];

            token.extend_from_slice(&start.to_le_bytes());
            token.extend_from_slice(&count.to_le_bytes());
            self.value(&token)
        }

        fn begin_node(&mut self, id: u32, type_id: u32, parent: u32, depth: u16) -> u32 {
            let index = self.node_count();

            self.push_u32(Section::NodeID, id);
            self.push_u32(Section::Type, type_id);
            self.push_u32(Section::Parent, parent);
            self.push_u16(Section::Depth, depth);

            for section in [
                Section::ChildStart,
                Section::ChildCount,
                Section::PropStart,
                Section::PropCount,
                Section::SlotStart,
                Section::ItemKeyStart,
                Section::ItemKeyCount,
                Section::EventStart,
                Section::Key,
                Section::Template,
            ] {
                self.push_u32(section, 0);
            }

            self.push_u16(Section::SlotCount, 0);
            self.push_u16(Section::EventCount, 0);

            index
        }

        fn set_children(&mut self, node: u32, children: &[u32]) {
            let start = (self.columns[Section::Child as usize].len() / 4) as u32;

            for child in children {
                self.push_u32(Section::Child, *child);
            }

            self.set_u32(Section::ChildStart, node, start);
            self.set_u32(Section::ChildCount, node, children.len() as u32);
        }

        fn set_props(&mut self, node: u32, props: &[(u32, u32)]) {
            let start = (self.columns[Section::Prop as usize].len() / 8) as u32;

            for (key, value) in props {
                self.push_u32(Section::Prop, *key);
                self.push_u32(Section::Prop, *value);
            }

            self.set_u32(Section::PropStart, node, start);
            self.set_u32(Section::PropCount, node, props.len() as u32);
        }

        fn set_slots(&mut self, node: u32, slots: &[u32]) {
            let start = (self.columns[Section::Slot as usize].len() / 4) as u32;

            for slot in slots {
                self.push_u32(Section::Slot, *slot);
            }

            self.set_u32(Section::SlotStart, node, start);
            self.set_u16(Section::SlotCount, node, slots.len() as u16);
        }

        fn set_key(&mut self, node: u32, key: u32) {
            self.set_u32(Section::Key, node, key);
        }

        fn finish(self) -> Vec<u8> {
            let node_count = self.node_count();
            let string_count = self.string_count();
            let prop_count = (self.columns[Section::Prop as usize].len() / 8) as u32;
            let value_count = (self.columns[Section::ValueIndex as usize].len() / 4) as u32;
            let string_bytes = self.columns[Section::String as usize].len() as u32;
            let item_key_count = (self.columns[Section::ItemKey as usize].len() / 4) as u32;
            let event_count = (self.columns[Section::Event as usize].len() / 4) as u32;
            let slot_count = (self.columns[Section::Slot as usize].len() / 4) as u32;

            let mut out = vec![0u8; HEADER_SIZE];
            let mut entries = Vec::new();
            let mut offset = HEADER_SIZE as u32;

            for column in &self.columns {
                let start = if column.is_empty() { 0 } else { offset };

                entries.extend_from_slice(&start.to_le_bytes());
                entries.extend_from_slice(&(column.len() as u32).to_le_bytes());
                entries.extend_from_slice(&(column.len() as u32).to_le_bytes());

                if !column.is_empty() {
                    out.extend_from_slice(column);
                    offset += column.len() as u32;
                }
            }

            let directory_offset = offset;

            out.extend_from_slice(&entries);

            out[0..4].copy_from_slice(&MAGIC);
            out[4..6].copy_from_slice(&VERSION.to_le_bytes());
            out[6..8].copy_from_slice(&1u16.to_le_bytes());
            out[8..12].copy_from_slice(&1u32.to_le_bytes());
            out[12..16].copy_from_slice(&node_count.to_le_bytes());
            out[16..20].copy_from_slice(&node_count.to_le_bytes());
            out[20..24].copy_from_slice(&prop_count.to_le_bytes());
            out[24..28].copy_from_slice(&value_count.to_le_bytes());
            out[28..32].copy_from_slice(&string_count.to_le_bytes());
            out[32..36].copy_from_slice(&string_bytes.to_le_bytes());
            out[36..40].copy_from_slice(&item_key_count.to_le_bytes());
            out[40..44].copy_from_slice(&event_count.to_le_bytes());
            out[44..48].copy_from_slice(&slot_count.to_le_bytes());
            out[48..52].copy_from_slice(&0u32.to_le_bytes());
            out[52..56].copy_from_slice(&0u32.to_le_bytes());
            let total = out.len() as u32;

            out[56..60].copy_from_slice(&directory_offset.to_le_bytes());
            out[60..64].copy_from_slice(&total.to_le_bytes());

            out
        }
    }

    fn tree_writer() -> Writer {
        let mut writer = Writer::new();
        let column = writer.string(b"column");
        let text = writer.string(b"text");
        let key = writer.string(b"key");
        let root_key = writer.string(b"root");
        let child_key = writer.string(b"k0");
        let title = writer.string(b"Title");
        let title_value = writer.string_value(title);
        let root = writer.begin_node(1, column, ROOT, 0);
        let child = writer.begin_node(2, text, 0, 1);

        writer.set_children(root, &[child]);
        writer.set_key(root, root_key);
        writer.set_props(child, &[(key, title_value)]);
        writer.set_key(child, child_key);

        writer
    }

    #[test]
    fn an_empty_buffer_parses() {
        let bytes = Writer::new().finish();
        let buffer = TreeBuffer::parse(&bytes).expect("parses");

        assert_eq!(buffer.node_count(), 0);
        assert_eq!(buffer.string_count(), 0);
        assert_eq!(buffer.value_count(), 0);
    }

    #[test]
    fn a_small_tree_reads_back() {
        let bytes = tree_writer().finish();
        let buffer = TreeBuffer::parse(&bytes).expect("parses");

        assert_eq!(buffer.node_count(), 2);
        assert_eq!(buffer.id(0).unwrap(), 1);
        assert_eq!(buffer.id(1).unwrap(), 2);
        assert_eq!(buffer.parent(0).unwrap(), None);
        assert_eq!(buffer.parent(1).unwrap(), Some(0));
        assert_eq!(buffer.depth(1).unwrap(), 1);

        let children: Vec<u32> = buffer.children(0).unwrap().collect();

        assert_eq!(children, vec![1]);

        let type_id = buffer.type_id(1).unwrap();

        assert_eq!(buffer.string(type_id).unwrap(), b"text");

        let props: Vec<(u32, u32)> = buffer.props(1).unwrap().collect();
        let key = props[0].0;

        assert_eq!(buffer.string(key).unwrap(), b"key");

        let Value::String(title) = buffer.value(props[0].1).unwrap() else {
            panic!("the prop value is a string");
        };

        assert_eq!(buffer.string(title).unwrap(), b"Title");
        assert_eq!(buffer.string(buffer.key(0).unwrap()).unwrap(), b"root");
        assert_eq!(buffer.string(buffer.key(1).unwrap()).unwrap(), b"k0");
    }

    #[test]
    fn every_value_tag_reads() {
        let mut writer = Writer::new();

        let null = writer.null_value();
        let yes = writer.bool_value(true);
        let no = writer.bool_value(false);
        let number = writer.number_value(-0.5);
        let first = writer.number_value(1.0);
        let second = writer.number_value(2.0);
        let array = writer.array_value(first, 2);
        let object = writer.object_value(0, 1);
        let bytes = writer.finish();
        let buffer = TreeBuffer::parse(&bytes).expect("parses");

        assert_eq!(buffer.value(null).unwrap(), Value::Null);
        assert_eq!(buffer.value(yes).unwrap(), Value::Bool(true));
        assert_eq!(buffer.value(no).unwrap(), Value::Bool(false));
        assert_eq!(buffer.value(number).unwrap(), Value::Number(-0.5));
        assert_eq!(buffer.value(array).unwrap(), Value::Array { start: first, len: 2 });
        assert_eq!(buffer.value(first + 1).unwrap(), Value::Number(2.0));
        assert_eq!(buffer.value(second).unwrap(), Value::Number(2.0));
        assert_eq!(buffer.value(object).unwrap(), Value::Object { start: 0, count: 1 });
        assert_eq!(buffer.value(99), Err(BufferError::BadValue));
    }

    #[test]
    fn a_lone_surrogate_stays_distinct() {
        let mut writer = Writer::new();
        let surrogate = writer.string(&[0xED, 0xA0, 0x80]);
        let replacement = writer.string(&[0xEF, 0xBF, 0xBD]);
        let empty = writer.string(b"");

        let bytes = writer.finish();
        let buffer = TreeBuffer::parse(&bytes).expect("parses");

        assert_ne!(surrogate, replacement);
        assert_eq!(buffer.string(surrogate).unwrap(), &[0xED, 0xA0, 0x80]);
        assert_eq!(buffer.string(replacement).unwrap(), &[0xEF, 0xBF, 0xBD]);
        assert_eq!(buffer.string(empty).unwrap(), b"");
        assert_eq!(buffer.string_count(), 3);
    }

    #[test]
    fn a_thousand_nodes_parse() {
        let mut writer = Writer::new();
        let text = writer.string(b"text");

        for index in 0..1000 {
            writer.begin_node(index + 1, text, ROOT, 0);
        }

        let bytes = writer.finish();
        let buffer = TreeBuffer::parse(&bytes).expect("parses");

        assert_eq!(buffer.node_count(), 1000);
        assert_eq!(buffer.id(999).unwrap(), 1000);
        assert_eq!(buffer.parent(999).unwrap(), None);
    }

    fn corrupted(buffer: &[u8], mutate: impl Fn(&mut Vec<u8>)) -> Result<(), BufferError> {
        let mut copy = buffer.to_vec();

        mutate(&mut copy);
        TreeBuffer::parse(&copy).map(|_| ())
    }

    #[test]
    fn corruption_is_an_error_not_a_panic() {
        let valid = tree_writer().finish();

        assert!(TreeBuffer::parse(&valid).is_ok());
        assert_eq!(corrupted(&valid, |bytes| bytes[0] = b'X'), Err(BufferError::BadMagic));
        assert_eq!(corrupted(&valid, |bytes| bytes[4] = 9), Err(BufferError::BadVersion));
        assert_eq!(
            corrupted(&valid, |bytes| bytes[56..60].copy_from_slice(&u32::MAX.to_le_bytes())),
            Err(BufferError::BadDirectory)
        );
        assert_eq!(
            corrupted(&valid, |bytes| bytes[60..64].copy_from_slice(&u32::MAX.to_le_bytes())),
            Err(BufferError::TooShort)
        );
        assert_eq!(
            corrupted(&valid, |bytes| bytes[4..8].fill(0xFF)),
            Err(BufferError::BadVersion)
        );

        let directory = u32::from_le_bytes([valid[56], valid[57], valid[58], valid[59]]) as usize;

        assert_eq!(
            corrupted(&valid, |bytes| bytes[directory + 4..directory + 8]
                .copy_from_slice(&u32::MAX.to_le_bytes())),
            Err(BufferError::BadDirectory)
        );

        let parent_offset =
            u32::from_le_bytes([valid[directory + 24], valid[directory + 25], valid[directory + 26], valid[directory + 27]])
                as usize;

        assert_eq!(
            corrupted(&valid, |bytes| bytes[parent_offset + 4..parent_offset + 8]
                .copy_from_slice(&1u32.to_le_bytes())),
            Err(BufferError::BadParent)
        );
    }

    #[test]
    fn a_depth_over_the_limit_is_rejected() {
        let mut writer = Writer::new();

        writer.begin_node(1, 0, ROOT, MAX_DEPTH + 1);

        assert_eq!(TreeBuffer::parse(&writer.finish()).err(), Some(BufferError::BadDepth));
    }

    #[test]
    fn building_up_node_by_node_stays_consistent() {
        let text = 0;

        for count in 0..200u32 {
            let mut writer = Writer::new();

            for index in 0..count {
                writer.begin_node(index + 1, text, ROOT, 0);
            }

            let bytes = writer.finish();
            let buffer = TreeBuffer::parse(&bytes).expect("parses");

            assert_eq!(buffer.node_count(), count);

            if count > 0 {
                assert_eq!(buffer.id(count - 1).unwrap(), count);
            }
        }
    }
}
