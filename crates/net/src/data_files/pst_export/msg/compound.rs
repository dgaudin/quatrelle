// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The compound file of a `.msg` (MS-OXMSG over MS-CFB): each storage's properties, as one
//! stream of 16-byte entries and a stream of its own for each value that has no fixed size
//! (2.4), and the names of the named ones, which the whole file shares (2.2.3).

use std::borrow::Cow;
use std::collections::{BTreeMap, HashSet};
use std::io::{Cursor, Write};

use cfb::{CompoundFile, Version};
use outlook_pst::ltp::prop_context::GuidValue;
use outlook_pst::messaging::named_prop::{PS_MAPI, PS_PUBLIC_STRINGS};
use outlook_pst::{UnicodePstName, UnicodePstProperty, UnicodePstPropertyKey, UnicodePstValue};

/// The headers of a property stream: the file's message (MS-OXMSG 2.4.1.1), a message attached
/// (2.4.1.2), each with its counts, and a recipient or an attachment (2.4.1.3).
pub(super) enum Header {
    Top { recipients: usize, files: usize },
    Attached { recipients: usize, files: usize },
    Part,
}

impl Header {
    fn bytes(&self) -> Result<Vec<u8>, String> {
        let (recipients, files, len) = match *self {
            Header::Top { recipients, files } => (recipients, files, 32),
            Header::Attached { recipients, files } => (recipients, files, 24),
            Header::Part => return Ok(vec![0; 8]),
        };
        let counts = [size(recipients)?.to_le_bytes(), size(files)?.to_le_bytes()].concat();
        // Eight bytes kept, the next recipient's and attachment's numbers, then their counts.
        let mut out = [vec![0; 8], counts.clone(), counts].concat();
        out.resize(len, 0);
        Ok(out)
    }
}

/// A `.msg` being written, in memory.
pub(super) struct Compound {
    file: CompoundFile<Cursor<Vec<u8>>>,
    /// The named properties used so far: the `n`th is property `0x8000 + n` in all the file.
    names: Vec<(GuidValue, Name)>,
}

#[derive(Clone, PartialEq, Eq)]
enum Name {
    Id(u32),
    Text(String),
}

fn io(e: impl std::fmt::Display) -> String {
    format!("the Outlook message file couldn't be made: {e}")
}

fn size(n: usize) -> Result<u32, String> {
    u32::try_from(n).map_err(io)
}

fn utf16(s: &str) -> Vec<u8> {
    s.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

/// `s` as property `id` keeps it: a text or a header block with its lines, anything else on one
/// line, its control characters spaces (as they are read, `pst/item.rs`).
fn clean(id: u16, s: &str) -> Cow<'_, str> {
    match id {
        0x1000 => Cow::Owned(s.replace('\0', " ").replace("\r\n", "\n").replace('\n', "\r\n")),
        0x007D => Cow::Owned(s.replace('\0', " ")),
        _ if s.contains(char::is_control) => Cow::Owned(s.replace(char::is_control, " ")),
        _ => Cow::Borrowed(s),
    }
}

/// A value of fixed size in the eight bytes of its entry.
fn fixed<const N: usize>(b: [u8; N]) -> [u8; 8] {
    let mut out = [0; 8];
    out.iter_mut().zip(b).for_each(|(o, b)| *o = b);
    out
}

impl Compound {
    pub(super) fn new() -> Result<Compound, String> {
        let mut file = CompoundFile::create_with_version(Version::V3, Cursor::new(Vec::new())).map_err(io)?;
        // CLSID_MailMessage: what tells a program that this compound file is a message.
        file.set_storage_clsid("/", "00020d0b-0000-0000-c000-000000000046".parse().map_err(io)?).map_err(io)?;
        Ok(Compound { file, names: Vec::new() })
    }

    pub(super) fn storage(&mut self, path: &str) -> Result<(), String> {
        self.file.create_storage(path).map_err(io)
    }

    fn stream(&mut self, path: &str, data: &[u8]) -> Result<(), String> {
        let mut s = self.file.create_stream(path).map_err(io)?;
        s.write_all(data).and_then(|()| s.flush()).map_err(io)
    }

    /// Write the properties of the storage `dir`: the first given for each id; an empty text, which
    /// the format has no place for, is none. `object`: it is an attachment whose value is a
    /// message, in a storage of its own.
    pub(super) fn properties(&mut self, dir: &str, header: &Header, props: &[UnicodePstProperty<'_>], object: bool) -> Result<(), String> {
        let mut entries = header.bytes()?;
        let mut entry = |id: u16, ty: u16, value: [u8; 8]| {
            entries.extend(((u32::from(id) << 16) | u32::from(ty)).to_le_bytes());
            // Readable and writable.
            entries.extend(6u32.to_le_bytes());
            entries.extend(value);
        };
        let mut had = HashSet::new();
        for p in props {
            let id = self.id(&p.key)?;
            if !had.insert(id) {
                continue;
            }
            let at = |ty: u16| format!("{dir}/__substg1.0_{id:04X}{ty:04X}");
            match p.value {
                UnicodePstValue::Integer16(n) => entry(id, 0x0002, fixed(n.to_le_bytes())),
                UnicodePstValue::Integer32(n) => entry(id, 0x0003, fixed(n.to_le_bytes())),
                UnicodePstValue::Floating64(n) => entry(id, 0x0005, n.to_le_bytes()),
                UnicodePstValue::Boolean(b) => entry(id, 0x000B, fixed([u8::from(b)])),
                UnicodePstValue::Time(t) => entry(id, 0x0040, t.to_le_bytes()),
                UnicodePstValue::Unicode(s) => {
                    let s = utf16(&clean(id, s));
                    if !s.is_empty() {
                        self.stream(&at(0x001F), &s)?;
                        // The size counts an end the stream doesn't have.
                        entry(id, 0x001F, fixed(size(s.len().saturating_add(2))?.to_le_bytes()));
                    }
                }
                UnicodePstValue::Binary(b) => {
                    self.stream(&at(0x0102), b)?;
                    entry(id, 0x0102, fixed(size(b.len())?.to_le_bytes()));
                }
                UnicodePstValue::MultipleUnicode(list) => {
                    // Each of several has its end, in its stream and its size.
                    let list: Vec<Vec<u8>> = list.iter().map(|s| utf16(&format!("{}\0", clean(id, s)))).collect();
                    let lengths = self.several(&at(0x101F), &list, 4)?;
                    entry(id, 0x101F, fixed(lengths.to_le_bytes()));
                }
                UnicodePstValue::MultipleBinary(list) => {
                    let lengths = self.several(&at(0x1102), list, 8)?;
                    entry(id, 0x1102, fixed(lengths.to_le_bytes()));
                }
            }
        }
        if object {
            entry(0x3701, 0x000D, [0xFF, 0xFF, 0xFF, 0xFF, 1, 0, 0, 0]);
        }
        self.stream(&format!("{dir}/__properties_version1.0"), &entries)
    }

    /// The values of a property that has several, each in its stream beside `at`, which holds
    /// their sizes (`each` bytes for one): the size of those.
    fn several<T: AsRef<[u8]>>(&mut self, at: &str, list: &[T], each: usize) -> Result<u32, String> {
        let mut lengths = Vec::new();
        for (i, b) in list.iter().enumerate() {
            self.stream(&format!("{at}-{i:08X}"), b.as_ref())?;
            lengths.extend(size(b.as_ref().len())?.to_le_bytes());
            lengths.resize((i + 1) * each, 0);
        }
        self.stream(at, &lengths)?;
        size(lengths.len())
    }

    /// The id of a property in this file: its own, or a named one's.
    fn id(&mut self, key: &UnicodePstPropertyKey<'_>) -> Result<u16, String> {
        let (set, name) = match key {
            UnicodePstPropertyKey::Tag(id) => return Ok(*id),
            UnicodePstPropertyKey::Named(set, UnicodePstName::Id(id)) => (set, Name::Id(*id)),
            UnicodePstPropertyKey::Named(set, UnicodePstName::String(s)) => (set, Name::Text((*s).to_string())),
        };
        let known = self.names.iter().position(|(s, n)| guid(s) == guid(set) && *n == name);
        let at = known.unwrap_or(self.names.len());
        if known.is_none() {
            self.names.push((*set, name));
        }
        u16::try_from(at).ok().and_then(|n| 0x8000u16.checked_add(n)).ok_or_else(|| io("too many named properties"))
    }

    /// The names of the named properties: their property sets, an entry for each, their texts, and
    /// the same entries again by hash (MS-OXMSG 2.2.3.1, 2.2.3.2).
    fn names(&mut self) -> Result<(), String> {
        let dir = "/__nameid_version1.0";
        self.storage(dir)?;
        let (mut sets, mut entries, mut texts): (Vec<[u8; 16]>, Vec<u8>, Vec<u8>) = Default::default();
        let mut hashed: BTreeMap<u32, Vec<u8>> = BTreeMap::new();
        for (n, (set, name)) in self.names.iter().enumerate() {
            let set = guid(set);
            let set = if set == guid(&PS_MAPI) {
                1
            } else if set == guid(&PS_PUBLIC_STRINGS) {
                2
            } else {
                3 + sets.iter().position(|s| *s == set).unwrap_or_else(|| {
                    sets.push(set);
                    sets.len() - 1
                })
            };
            let (first, hash, is_text) = match name {
                Name::Id(id) => (*id, *id, 0),
                Name::Text(s) => {
                    let (at, s) = (size(texts.len())?, utf16(s));
                    texts.extend(size(s.len())?.to_le_bytes());
                    texts.extend(&s);
                    texts.resize(texts.len().next_multiple_of(4), 0);
                    (at, crc32(&s), 1)
                }
            };
            let kind = (size(set)? << 1) | is_text;
            let rest = ((size(n)? << 16) | kind).to_le_bytes();
            entries.extend([first.to_le_bytes(), rest].concat());
            hashed.entry((hash ^ kind) % 0x1F).or_default().extend([hash.to_le_bytes(), rest].concat());
        }
        self.stream(&format!("{dir}/__substg1.0_00020102"), &sets.concat())?;
        self.stream(&format!("{dir}/__substg1.0_00030102"), &entries)?;
        self.stream(&format!("{dir}/__substg1.0_00040102"), &texts)?;
        for (bucket, entries) in hashed {
            self.stream(&format!("{dir}/__substg1.0_{:04X}0102", 0x1000 + bucket), &entries)?;
        }
        Ok(())
    }

    /// The whole file.
    pub(super) fn finish(mut self) -> Result<Vec<u8>, String> {
        self.names()?;
        self.file.flush().map_err(io)?;
        Ok(self.file.into_inner().into_inner())
    }
}

/// A property set's GUID as the file keeps it.
fn guid(g: &GuidValue) -> [u8; 16] {
    let mut out = [0; 16];
    let bytes = g.data1().to_le_bytes().into_iter().chain(g.data2().to_le_bytes()).chain(g.data3().to_le_bytes()).chain(*g.data4());
    out.iter_mut().zip(bytes).for_each(|(o, b)| *o = b);
    out
}

/// The hash of a name: a CRC-32 that starts and ends as it is (MS-OXMSG 2.2.3.2.2).
fn crc32(bytes: &[u8]) -> u32 {
    bytes.iter().fold(0, |crc, b| (0..8).fold(crc ^ u32::from(*b), |c, _| (c >> 1) ^ if c & 1 == 1 { 0xEDB8_8320 } else { 0 }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The hashes Outlook's own files have for these names.
    #[test]
    fn names_are_hashed_as_outlook_hashes_them() {
        assert_eq!(crc32(&utf16("Keywords")), 0x2EDA_4D3B);
        assert_eq!(crc32(&utf16("123456789")), 0xC58B_273A);
    }
}
